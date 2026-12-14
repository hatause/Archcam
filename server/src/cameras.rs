use super::*;
use ort::{session::Session, value::Tensor};
use std::{collections::HashMap, process::Stdio};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::watch,
    time::{Duration, sleep, timeout},
};
pub type Controls = tokio::sync::Mutex<HashMap<String, i64>>;
#[derive(Deserialize, ToSchema)]
pub struct Debug {
    room: String,
    people: i64,
}
#[utoipa::path(post,path="/api/v1/debug",request_body=Debug,responses((status=200,body=Room)))]
pub async fn debug(
    State(a): State<App>,
    Extension(u): Extension<User>,
    Json(d): Json<Debug>,
) -> Res<Json<Room>> {
    u.admin()?;
    if env("DEBUG", "false") != "true" || !(-4..=500).contains(&d.people) {
        return Err(denied());
    }
    let r: Room =
        sqlx::query_as("SELECT r.*,c.* FROM room r JOIN camera c ON r.name=c.room WHERE r.name=$1")
            .bind(&d.room)
            .fetch_optional(&a.db)
            .await?
            .ok_or_else(denied)?;
    if d.people != -3 {
        a.controls.lock().await.insert(d.room, d.people);
    }
    Ok(Json(r))
}
enum Frame {
    Count(i64),
    Pixels(Vec<u8>),
}
trait FrameSource: Send {
    async fn next(&mut self) -> Option<Frame>;
}
struct Sim {
    app: App,
    index: i64,
    room: String,
    start: i64,
}
impl FrameSource for Sim {
    async fn next(&mut self) -> Option<Frame> {
        sleep(Duration::from_millis(500)).await;
        let s = &self.app.config;
        let t = (now() - self.start + self.index * s.offset) % s.period;
        let manual = self
            .app
            .controls
            .lock()
            .await
            .get(&self.room)
            .copied()
            .unwrap_or(-2);
        match manual {
            -1 => None,
            -2 => Some(Frame::Count(
                s.steps
                    .iter()
                    .rev()
                    .find(|(v, _)| *v <= t)
                    .map_or(0, |v| v.1),
            )),
            n => Some(Frame::Count(n)),
        }
    }
}
struct Video {
    rx: watch::Receiver<Option<Vec<u8>>>,
}
impl FrameSource for Video {
    async fn next(&mut self) -> Option<Frame> {
        self.rx.changed().await.ok()?;
        self.rx.borrow_and_update().clone().map(Frame::Pixels)
    }
}
fn video(kind: String, mut url: String) -> Video {
    let (send, rx) = watch::channel(None);
    tokio::spawn(async move {
        loop {
            let mut ff = Command::new(env("FFMPEG", "ffmpeg"));
            #[cfg(windows)]
            ff.creation_flags(0x08000000);
            ff.kill_on_drop(true)
                .stderr(Stdio::null())
                .stdout(Stdio::piped())
                .args(["-nostdin", "-loglevel", "error"]);
            match kind.as_str() {
                "file" => {
                    ff.args(["-re", "-stream_loop", "-1"]);
                }
                "rtsp" => {
                    ff.args(["-rtsp_transport", "tcp", "-timeout", "5000000"]);
                }
                "webcam" if cfg!(windows) => {
                    let mut list = Command::new(env("FFMPEG", "ffmpeg"));
                    #[cfg(windows)]
                    list.creation_flags(0x08000000);
                    if let Ok(index) = url.parse::<usize>()
                        && let Ok(out) = list
                            .args(["-list_devices", "true", "-f", "dshow", "-i", "dummy"])
                            .output()
                            .await
                        && let Some(name) = String::from_utf8_lossy(&out.stderr)
                            .lines()
                            .filter(|l| l.contains("(video)"))
                            .nth(index)
                            .and_then(|l| l.split('"').nth(1))
                    {
                        url = name.into()
                    }
                    ff.args(["-f", "dshow"]);
                    if !url.starts_with("video=") {
                        url = format!("video={url}")
                    }
                }
                "webcam" => {
                    ff.args(["-f", "v4l2"]);
                    if !url.starts_with('/') {
                        url = format!("/dev/video{url}")
                    }
                }
                _ => return,
            }
            if let Ok(mut child)=ff.args(["-i",&url,"-an","-vf","fps=2,scale=640:640:force_original_aspect_ratio=decrease,pad=640:640:(ow-iw)/2:(oh-ih)/2:color=0x727272","-pix_fmt","rgb24","-f","rawvideo","pipe:1"]).spawn(){
let mut pipe=child.stdout.take().unwrap();
loop{let mut bytes=vec![0;640*640*3];if !matches!(timeout(Duration::from_secs(num("OFFLINE_SEC",10) as u64),pipe.read_exact(&mut bytes)).await,Ok(Ok(_))){break}
if send.send(Some(bytes)).is_err(){return}}
let _=child.kill().await;}
            if send.send(None).is_err() {
                return;
            }
            sleep(Duration::from_secs(2)).await;
        }
    });
    Video { rx }
}
trait Detector {
    fn infer(&mut self, p: &[u8]) -> anyhow::Result<(i64, f64)>;
}
struct Yolo(Session, f32);
impl Detector for Yolo {
    fn infer(&mut self, p: &[u8]) -> anyhow::Result<(i64, f64)> {
        let mut img = vec![0f32; p.len()];
        for (i, b) in p.iter().enumerate() {
            img[i % 3 * 640 * 640 + i / 3] = *b as f32 / 255.;
        }
        let t =
            Tensor::from_array(([1usize, 3, 640, 640], img)).map_err(|e| anyhow::anyhow!("{e}"))?;
        let out = self.0.run(ort::inputs![t])?;
        let (s, b) = out[0].try_extract_tensor::<f32>()?;
        anyhow::ensure!(s.len() == 3 && s[1] == 84, "YOLO COCO");
        let n = s[2] as usize;
        let th = self.1;
        let mut hits: Vec<_> = (0..n)
            .filter(|&i| b[4 * n + i] >= th && (5..84).all(|j| b[j * n + i] <= b[4 * n + i]))
            .collect();
        hits.sort_by(|i, j| b[4 * n + j].total_cmp(&b[4 * n + i]));
        let mut kept: Vec<usize> = vec![];
        for i in hits {
            if kept.iter().all(|&j| {
                let width = |k: usize| {
                    let (x, y, w, h) = (
                        b[k * n + i],
                        b[k * n + j],
                        b[(k + 2) * n + i] / 2.,
                        b[(k + 2) * n + j] / 2.,
                    );
                    ((x + w).min(y + h) - (x - w).max(y - h)).max(0.)
                };
                let area = width(0) * width(1);
                area < 0.45 * (b[2 * n + i] * b[3 * n + i] + b[2 * n + j] * b[3 * n + j] - area)
            }) {
                kept.push(i)
            }
        }
        Ok((
            kept.len() as i64,
            kept.first().map_or(0., |i| b[4 * n + i] as f64),
        ))
    }
}
fn model(threshold: f32) -> Option<Yolo> {
    let file = env("MODEL", "yolo11n.onnx");
    if !std::path::Path::new(&file).exists() {
        return None;
    }
    std::panic::catch_unwind(|| {
        Some(Yolo(
            Session::builder()
                .ok()?
                .with_intra_threads(2)
                .ok()?
                .commit_from_file(file)
                .ok()?,
            threshold,
        ))
    })
    .ok()
    .flatten()
}
pub async fn start(a: &App) -> Res<()> {
    sqlx::query("UPDATE camera SET status='unknown',seen=0,since=0")
        .execute(&a.db)
        .await?;
    for (i, r) in sqlx::query_as::<_, Room>(ROOMS)
        .fetch_all(&a.db)
        .await?
        .into_iter()
        .enumerate()
    {
        let a = a.clone();
        tokio::spawn(async move {
            let default = env(
                &format!("CAM_{}", r.name.replace('-', "_")),
                a.config
                    .sources
                    .get(&r.name)
                    .map_or("simulator", String::as_str),
            );
            loop {
                let (input, threshold) = sqlx::query_as::<_, (String, f64)>(
                    "SELECT input,threshold FROM devices WHERE room=$1",
                )
                .bind(&r.name)
                .fetch_optional(&a.db)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| {
                    (
                        String::new(),
                        env("THRESHOLD", "0.45").parse().unwrap_or(0.45),
                    )
                });
                let src = if input.is_empty() { &default } else { &input };
                if let Some((kind, url)) = src.split_once(':') {
                    run(
                        a.clone(),
                        r.name.clone(),
                        kind,
                        video(kind.into(), url.into()),
                        threshold as f32,
                    )
                    .await
                } else if src == "simulator" {
                    run(
                        a.clone(),
                        r.name.clone(),
                        "simulator",
                        Sim {
                            app: a.clone(),
                            index: i as i64,
                            room: r.name.clone(),
                            start: now(),
                        },
                        threshold as f32,
                    )
                    .await
                } else {
                    break;
                }
            }
        });
    }
    Ok(())
}
async fn run<S: FrameSource>(a: App, room: String, kind: &str, mut source: S, threshold: f32) {
    let mut yolo = if kind != "simulator" {
        model(threshold)
    } else {
        None
    };
    let detector = if kind == "simulator" {
        "simulator"
    } else if yolo.is_some() {
        "yolo"
    } else {
        "motion_low_reliability"
    };
    let mut prev: Vec<u8> = vec![];
    let mut same = 0;
    let (mut status, mut pending, mut first, mut seen, mut saved) = ("unknown", "", 0, 0, 0);
    let mut last = -1;
    let mut fps;
    let mut tick = std::time::Instant::now();
    loop {
        let restart = {
            let mut ctrl = a.controls.lock().await;
            if ctrl.get(&room) == Some(&-4) {
                ctrl.remove(&room);
                true
            } else {
                false
            }
        };
        if restart {
            let _ = sqlx::query("UPDATE camera SET status='unknown',since=0,seen=0 WHERE room=$1")
                .bind(&room)
                .execute(&a.db)
                .await;
            return;
        }
        let f = timeout(Duration::from_secs(1), source.next())
            .await
            .ok()
            .flatten();
        let detection = match f {
            Some(Frame::Count(n)) => Some((n, 1.)),
            Some(Frame::Pixels(p)) => {
                #[cfg(feature = "desktop")]
                if let Ok(mut preview) = a.preview.lock()
                    && preview.name == room
                {
                    preview.frame = Some((now(), p.clone()));
                }
                let sample: Vec<_> = (160..480)
                    .step_by(6)
                    .flat_map(|y| (160..480).step_by(6).map(move |x| 3 * (640 * y + x) + 1))
                    .map(|i| p[i])
                    .collect();
                let diff = sample
                    .iter()
                    .zip(&prev)
                    .filter(|(x, y)| x.abs_diff(**y) > 20)
                    .count();
                same = if sample == prev { same + 1 } else { 0 };
                let fault = same >= 30
                    || sample
                        .windows(2)
                        .filter(|v| v[0].abs_diff(v[1]) > 10)
                        .count()
                        < 7;
                prev = sample;
                if fault {
                    None
                } else if let Some(m) = &mut yolo {
                    tokio::task::block_in_place(|| m.infer(&p).ok())
                } else {
                    Some((i64::from(diff > 80), 0.3))
                }
            }
            None => None,
        };
        let t = now();
        let mut next = status;
        let (n, score) = if let Some((n, score)) = detection {
            fps = 1. / tick.elapsed().as_secs_f64().max(0.01);
            tick = std::time::Instant::now();
            seen = t;
            let target = if n > 0 { "occupied" } else { "empty" };
            if pending != target {
                pending = target;
                first = t
            } else if t - first
                >= if target == "occupied" {
                    num("OCCUPIED_SEC", 2)
                } else if status == "occupied" {
                    num("EMPTY_SEC", 120)
                } else {
                    1
                }
            {
                next = target
            }
            (n, score)
        } else {
            if t - seen < num("OFFLINE_SEC", 10) {
                // Slow streams can miss a poll. Require another positive frame,
                // but never count missing frames towards clearing a room.
                if pending != "occupied" {
                    pending = "";
                }
                continue;
            }
            pending = "";
            next = "unknown";
            fps = 0.;
            (-1, 0.)
        };
        if next == status && last == n && t - saved < 3 {
            continue;
        }
        let persist=async{
let mut tx=write(&a).await?;
sqlx::query("UPDATE camera SET source=$1,status=$2,people=$3,confidence=$4,seen=$5,fps=$6,detector=$7,since=CASE WHEN status<>$2 THEN $8 ELSE since END WHERE room=$9").bind(kind).bind(next).bind(n).bind(score).bind(seen).bind(fps).bind(detector).bind(t).bind(&room).execute(&mut *tx).await?;
if next!=status||last!=-1&&n==-1||saved==0&&n==-1{
if next=="unknown"||status=="unknown"{emit(&mut tx,if next=="unknown"{"camera_offline"}else{"camera_online"},&room,0,0,next,score).await?;}
emit(&mut tx,"occupancy_changed",&room,0,0,next,score).await?;
tracing::info!(room,kind,detector,people=n,state=next,score);}
tx.commit().await?;Ok::<_,Failure>(())
}.await;
        if persist.is_ok() {
            status = next;
            saved = t;
            last = n
        }
        if n < 0 {
            sleep(Duration::from_millis(250)).await
        }
    }
}
