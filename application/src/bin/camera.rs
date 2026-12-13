use aitutor::*;
use anyhow::{Context, Result, ensure};
use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder};
use ort::{session::Session, value::Tensor};
use serde_json::Value;
use std::{
    io::Read,
    process::{Command, Stdio},
    time::Duration,
};
#[derive(Default)]
struct Stable {
    count: i32,
    state: Option<bool>,
}
impl Stable {
    fn tick(&mut self, hit: bool) -> Option<bool> {
        self.count = if hit {
            self.count.max(0) + 1
        } else {
            self.count.min(0) - 1
        }
        .clamp(-4, 2);
        if self.count == 2 {
            self.state = Some(true)
        } else if self.count == -4 {
            self.state = Some(false)
        }
        self.state
    }
}
#[derive(Default)]
struct Watch {
    last: Vec<u8>,
    same: u32,
}
impl Watch {
    fn inspect(&mut self, img: &RgbImage) -> &'static str {
        let mut values = Vec::with_capacity(4096);
        for y in (168..472).step_by(6) {
            for x in (168..472).step_by(6) {
                let [r, g, b] = img.get_pixel(x, y).0;
                values.push(((r as u32 * 3 + g as u32 * 6 + b as u32) / 10) as u8);
            }
        }
        if values == self.last {
            self.same += 1
        } else {
            self.same = 0
        }
        let mean = values.iter().map(|&v| v as f32).sum::<f32>() / values.len() as f32;
        let variance = values
            .iter()
            .map(|&v| (v as f32 - mean).powi(2))
            .sum::<f32>()
            / values.len() as f32;
        let edges = values
            .windows(2)
            .filter(|p| p[0].abs_diff(p[1]) > 10)
            .count();
        self.last = values;
        if mean < 12. || mean > 246. || variance < 36. || edges < 7 {
            "blocked"
        } else if self.same >= 30 {
            "frozen"
        } else {
            ""
        }
    }
}
fn detect(model: &mut Session, img: &mut RgbImage, threshold: f32) -> Result<f32> {
    let mut chw = vec![0f32; 3 * 640 * 640];
    for (i, p) in img.pixels().enumerate() {
        for k in 0..3 {
            chw[k * 640 * 640 + i] = p[k] as f32 / 255.
        }
    }
    let tensor =
        Tensor::from_array(([1usize, 3, 640, 640], chw)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let outputs = model.run(ort::inputs![tensor])?;
    let (shape, out) = outputs[0].try_extract_tensor::<f32>()?;
    ensure!(
        shape.len() == 3 && shape[1] == 84,
        "Нужна YOLO COCO [1,84,N], получено {shape:?}"
    );
    let n = shape[2] as usize;
    let (mut best, mut idx) = (0f32, 0);
    for i in 0..n {
        let p = out[n * 4 + i];
        if p > best && (5..84).all(|k| out[n * k + i] <= p) {
            best = p;
            idx = i
        }
    }
    if best >= threshold {
        let x = out[idx];
        let y = out[n + idx];
        let w = out[2 * n + idx] * 0.5;
        let h = out[3 * n + idx] * 0.5;
        let [l, t, r, b] = [x - w, y - h, x + w, y + h].map(|v| v.clamp(0., 639.) as u32);
        let mark = Rgb([255, 116, 39]);
        for x in l..=r {
            img.put_pixel(x, t, mark);
            img.put_pixel(x, b, mark)
        }
        for y in t..=b {
            img.put_pixel(l, y, mark);
            img.put_pixel(r, y, mark)
        }
    }
    Ok(best)
}
fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    let room = env("ROOM");
    let src = env("SOURCE");
    let mut model = Session::builder()?
        .with_intra_threads(2)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .commit_from_file(env("MODEL"))?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()?;
    let mut threshold = 0.45;
    loop {
        let mut ff = Command::new(std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into()));
        ff.args(["-nostdin", "-loglevel", "error"]);
        if src.starts_with("rtsp://") {
            ff.args(["-rtsp_transport", "tcp", "-timeout", "7000000"]);
        }
        if src.starts_with("video=") {
            ff.args(["-f", "dshow"]);
        }
        if std::path::Path::new(&src).is_file() {
            ff.arg("-re");
        }
        let mut child=ff.args(["-i",&src,"-an","-vf","fps=2,scale=640:640:force_original_aspect_ratio=decrease,pad=640:640:(ow-iw)/2:(oh-ih)/2:color=0x727272","-pix_fmt","rgb24","-f","rawvideo","pipe:1"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().context("Не найден FFmpeg")?;
        let mut stream = child.stdout.take().unwrap();
        let mut stable = Stable::default();
        let mut watch = Watch::default();
        let mut bytes = vec![0; 640 * 640 * 3];
        let mut frames = 0;
        while stream.read_exact(&mut bytes).is_ok() {
            frames += 1;
            let seen = chrono::Utc::now().to_rfc3339();
            let mut img = RgbImage::from_raw(640, 640, bytes.clone()).unwrap();
            let fault = watch.inspect(&img);
            let score = if fault.is_empty() {
                detect(&mut model, &mut img, threshold)?
            } else {
                0.
            };
            let observation = if fault.is_empty() {
                stable.tick(score >= threshold)
            } else {
                stable = Stable::default();
                Some(false)
            };
            if let Some(state) = observation {
                let mut jpeg = vec![];
                JpegEncoder::new_with_quality(&mut jpeg, 72).encode_image(&img)?;
                let res = client
                    .post(format!("{}/camera", api()))
                    .bearer_auth(env("CAMERA_KEY"))
                    .query(&[
                        ("room", room.clone()),
                        ("present", (state as u8).to_string()),
                        ("confidence", score.to_string()),
                        ("seen", seen),
                        ("fault", fault.to_string()),
                    ])
                    .header("Content-Type", "image/jpeg")
                    .body(jpeg)
                    .send()
                    .and_then(|r| r.error_for_status())
                    .and_then(|r| r.json::<Value>());
                match res {
                    Ok(j) => {
                        threshold = j["threshold"].as_f64().unwrap_or(0.45) as f32;
                        if frames % 4 == 0 {
                            println!("{room} · {} · {score:.3} {fault}", state as u8)
                        }
                    }
                    Err(e) => eprintln!("Кадр не принят {:?}", e.status()),
                }
            }
        }
        let _ = child.wait();
        if std::env::var("ONCE").as_deref() == Ok("1") {
            ensure!(frames >= 4, "Недостаточно кадров");
            break;
        }
        eprintln!("Поток прерван · повтор через 3 с");
        std::thread::sleep(Duration::from_secs(3));
    }
    Ok(())
}
#[test]
fn camera_quality() {
    let mut w = Watch::default();
    assert_eq!(w.inspect(&RgbImage::new(640, 640)), "blocked");
    let mut img = RgbImage::from_fn(640, 640, |x, y| Rgb([((x + y) * 4) as u8; 3]));
    for _ in 0..30 {
        assert_eq!(w.inspect(&img), "")
    }
    assert_eq!(w.inspect(&img), "frozen");
    img.put_pixel(168, 168, Rgb([255; 3]));
    assert_eq!(w.inspect(&img), "");
}
#[test]
fn one_miss_does_not_release() {
    let mut s = Stable::default();
    assert_eq!(s.tick(true), None);
    assert_eq!(s.tick(true), Some(true));
    assert_eq!(s.tick(false), Some(true));
    s.tick(false);
    s.tick(false);
    assert_eq!(s.tick(false), Some(false))
}
