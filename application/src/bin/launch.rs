#![cfg_attr(windows, windows_subsystem = "windows")]
use anyhow::{Result, ensure};
use std::{
    fs,
    path::Path,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::Duration,
};
fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c
}
fn secret() -> String {
    let mut buf = [0; 32];
    getrandom::fill(&mut buf).expect("OS random");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}
fn run(c: &mut Command) -> Result<()> {
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("startup.log")?;
    ensure!(
        c.stderr(log).stdout(Stdio::null()).status()?.success(),
        "Не удалось запустить {}",
        c.get_program().to_string_lossy()
    );
    Ok(())
}
fn start(name: &str) -> Result<Child> {
    Ok(command(&format!("./{name}.exe"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?)
}
fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}
fn main() {
    if let Err(e) = launch() {
        let _ = fs::write("launch-error.txt", e.to_string());
        if !std::env::args().any(|a| a == "--check") {
            let _ = command("notepad.exe").arg("launch-error.txt").spawn();
        }
        std::process::exit(1)
    }
}
fn launch() -> Result<()> {
    std::env::set_current_dir(std::env::current_exe()?.parent().unwrap())?;
    let check = std::env::args().any(|a| a == "--check");
    let Ok(_lock) = std::net::TcpListener::bind("127.0.0.1:18089") else {
        anyhow::bail!("Айтутор уже запущен или порт 18089 занят")
    };
    if !Path::new(".env").exists() {
        ensure!(
            !Path::new("data/PG_VERSION").exists(),
            "Восстановите .env для имеющейся базы"
        );
        fs::write(
            ".env",
            format!(
                "DATABASE_URL=postgres://aitutor:{}@127.0.0.1:55449/postgres\nADMIN_KEY={}\nDESKTOP_KEY={}\nCAMERA_KEY={}\nBOT_KEY={}\nTELOXIDE_TOKEN=\nSUPERUSER_ID=\nBIND=127.0.0.1:18088\nAPI_URL=http://127.0.0.1:18088\nMODEL=yolo11n.onnx\nFFMPEG=./ffmpeg.exe\nORT_DYLIB_PATH=./onnxruntime.dll\nROOM=\nSOURCE=\n",
                secret(),
                secret(),
                secret(),
                secret(),
                secret()
            ),
        )?;
    }
    let settings: std::collections::HashMap<_, _> =
        dotenvy::from_path_iter(".env")?.collect::<Result<_, _>>()?;
    let value = |k: &str| settings.get(k).map(|s| s.as_str()).unwrap_or("");
    if !Path::new("data/PG_VERSION").exists() {
        let pw = value("DATABASE_URL")
            .split("aitutor:")
            .nth(1)
            .and_then(|v| v.split('@').next())
            .ok_or(anyhow::anyhow!("DATABASE_URL"))?;
        fs::write("init.pw", pw)?;
        let ok = run(command("pgsql/bin/initdb.exe").args([
            "-D",
            "data",
            "-U",
            "aitutor",
            "--pwfile=init.pw",
            "-A",
            "scram-sha-256",
            "-E",
            "UTF8",
            "--locale=C",
        ]));
        fs::remove_file("init.pw")?;
        ok?;
    }
    let pg = || {
        let mut c = command("pgsql/bin/pg_ctl.exe");
        c.args(["-D", "data"]);
        c
    };
    let own = !pg().arg("status").stdout(Stdio::null()).status()?.success();
    if own {
        run(pg().args([
            "-l",
            "postgres.log",
            "-o",
            "-h 127.0.0.1 -p 55449",
            "-w",
            "start",
        ]))?;
    }
    let mut children = Vec::new();
    let outcome = (|| -> Result<()> {
        ensure!(
            std::net::TcpListener::bind("127.0.0.1:18088").is_ok(),
            "Порт API уже занят"
        );
        children.push(start("server")?);
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()?;
        let mut up = false;
        for _ in 0..50 {
            sleep(Duration::from_millis(250));
            if children[0].try_wait()?.is_some() {
                break;
            }
            if client
                .get("http://127.0.0.1:18088/rooms")
                .bearer_auth(value("ADMIN_KEY"))
                .send()
                .is_ok_and(|r| r.status().is_success())
            {
                up = true;
                break;
            }
        }
        ensure!(up, "API не запустился. Проверьте .env и postgres.log");
        if !check {
            if !value("TELOXIDE_TOKEN").is_empty() && !value("SUPERUSER_ID").is_empty() {
                children.push(start("aitutor-bot")?)
            }
            if !value("SOURCE").is_empty() && !value("ROOM").is_empty() {
                children.push(start("camera")?)
            }
            run(command("./desktop.exe").arg("--admin"))?;
        }
        Ok(())
    })();
    for child in children.iter_mut().rev() {
        stop(child)
    }
    if own {
        run(pg().args(["-m", "fast", "-w", "stop"]))?
    }
    outcome
}
