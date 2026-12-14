use super::*;
use axum::extract::{Path, Query};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
pub(super) type Heat = Vec<(i64, i64, i64)>;
pub(super) struct View {
    pub d: Dashboard,
    pub bookings: Vec<Booking>,
    pub version: i64,
    pub inputs: Vec<(String, String, f64)>,
}
#[derive(Clone)]
pub(super) enum Job {
    Book(String, i64),
    Cancel(i64),
    Device(String, String, f64),
    Sim(String, i64),
    Stats(String),
    Preview(String),
    Read,
    Save(i64, Vec<Lesson>),
    Excel(String, String),
    Rollback,
    Stop,
}
pub(super) enum Update {
    View(Box<View>),
    Text(String),
    Table(i64, Vec<Lesson>),
    Heat(String, Heat),
    Report(String),
    Offline(String),
    Picture(String, Vec<u8>, std::sync::Arc<()>),
}
fn owner() -> i64 {
    num("SUPERUSER_ID", 0)
}
async fn snapshot(a: &App) -> Res<View> {
    let u = account(a, owner()).await?;
    u.admin()?;
    let d = rooms(State(a.clone()), Extension(u.clone())).await?.0;
    let bookings = booking::list(
        State(a.clone()),
        Extension(u),
        Query(booking::List { all: Some(true) }),
    )
    .await?
    .0;
    let version = sqlx::query_scalar("SELECT version FROM guard")
        .fetch_one(&a.db)
        .await?;
    let inputs = sqlx::query_as("SELECT room,input,threshold FROM devices")
        .fetch_all(&a.db)
        .await?;
    Ok(View {
        d,
        bookings,
        version,
        inputs,
    })
}
fn report(r: excel::Report) -> Update {
    Update::Report(format!(
        "{}. Принято {} · ошибок {}\n{}",
        if r.applied {
            "Расписание сохранено"
        } else {
            "Неделя не изменена"
        },
        r.accepted,
        r.errors.len(),
        r.errors.join("\n")
    ))
}
async fn action(a: &App, j: Job) -> Res<Update> {
    let u = account(a, owner()).await?;
    u.admin()?;
    let state = State(a.clone());
    let text = match j {
        Job::Book(room, minutes) => {
            let mut headers = HeaderMap::new();
            headers.insert(
                "idempotency-key",
                format!("pc-{}", Utc::now().timestamp_nanos_opt().unwrap())
                    .parse()
                    .unwrap(),
            );
            let b = booking::create(
                state,
                Extension(u),
                headers,
                Json(booking::RequestSlot {
                    room,
                    starts: 0,
                    minutes,
                }),
            )
            .await?
            .0;
            format!("Бронь №{} · {} оформлена", b.id, b.room)
        }
        Job::Cancel(id) => {
            let b = booking::change(state, Extension(u), Path((id, "cancel".into())))
                .await?
                .0;
            format!("Бронь №{id} снята · {}", b.room)
        }
        Job::Device(room, input, threshold) => {
            if !(input.is_empty()
                || input == "simulator"
                || input
                    .strip_prefix("webcam:")
                    .is_some_and(|i| i.parse::<usize>().is_ok())
                || input
                    .strip_prefix("file:")
                    .is_some_and(|s| std::path::Path::new(s).is_file()))
            {
                return Err(err("source", "Проверьте индекс или путь к файлу"));
            }
            sqlx::query("INSERT INTO devices VALUES($1,$2,$3) ON CONFLICT(room) DO UPDATE SET input=excluded.input,threshold=excluded.threshold").bind(&room).bind(input).bind(threshold).execute(&a.db).await?;
            a.controls.lock().await.insert(room.clone(), -4);
            format!("{room} · перезапуск камеры")
        }
        Job::Sim(room, n) => {
            if !(-2..=500).contains(&n)
                || sqlx::query_scalar::<_, String>("SELECT source FROM camera WHERE room=$1")
                    .bind(&room)
                    .fetch_one(&a.db)
                    .await?
                    != "simulator"
            {
                return Err(err("sim", "Доступно только для симулятора"));
            }
            a.controls.lock().await.insert(room.clone(), n);
            format!("{room} · сценарий изменён")
        }
        Job::Stats(room) => {
            let data=sqlx::query_as("SELECT CAST(minute/60 AS BIGINT),CAST(SUM(busy) AS BIGINT),COUNT(*) FROM observations WHERE minute>=$1 AND (room=$2 OR $2='') GROUP BY 1 ORDER BY 1").bind(now()/60-40320).bind(&room).fetch_all(&a.db).await?;
            return Ok(Update::Heat(room, data));
        }
        Job::Preview(name) => {
            let mut view = a.preview.lock().unwrap();
            view.name = name;
            view.frame = None;
            return Ok(Update::Text(String::new()));
        }
        Job::Read => {
            let mut tx = write(a).await?;
            let version = sqlx::query_scalar("SELECT version FROM guard")
                .fetch_one(&mut *tx)
                .await?;
            let list = sqlx::query_as(&format!("{LESSONS} ORDER BY weekday,start_min,room"))
                .fetch_all(&mut *tx)
                .await?;
            tx.commit().await?;
            return Ok(Update::Table(version, list));
        }
        Job::Save(version, rows) => {
            if rows.is_empty()
                || rows.len() > 10000
                || rows.iter().any(|l| {
                    !(1..=7).contains(&l.weekday)
                        || l.start_min < 0
                        || l.start_min >= l.end_min
                        || l.end_min > 1440
                })
            {
                return Err(err(
                    "week",
                    "Нужны занятия с корректным временем начала и конца",
                ));
            }
            let rows = rows
                .into_iter()
                .enumerate()
                .map(|(i, l)| (format!("Строка {}", i + 1), l))
                .collect();
            return Ok(report(
                excel::apply(
                    a,
                    &u,
                    "strict",
                    rows,
                    vec![],
                    "desktop".into(),
                    Some(version),
                )
                .await?
                .0,
            ));
        }
        Job::Excel(path, mode) => {
            let f = std::path::Path::new(path.trim_matches('"'));
            if !f.is_file() || f.metadata().map_or(true, |m| m.len() > 5000000) {
                return Err(err("file", "Выберите XLSX или XLS до 5 МБ"));
            }
            let bytes = std::fs::read(f).map_err(|_| err("file", "Не удалось прочитать файл"))?;
            return Ok(report(excel::ingest(a, &u, &mode, bytes).await?.0));
        }
        Job::Rollback => format!(
            "Восстановлена версия {}",
            excel::rollback(state, Extension(u)).await?.0
        ),
        Job::Stop => unreachable!(),
    };
    Ok(Update::Text(text))
}
pub(super) fn spawn(rx: Receiver<Job>, out: Sender<Update>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let result = start(rx, &out);
        let _ = out.send(Update::Offline(
            result
                .err()
                .map_or_else(|| "Сервер остановлен".into(), |e| e.to_string()),
        ));
    })
}
fn start(rx: Receiver<Job>, out: &Sender<Update>) -> anyhow::Result<()> {
    anyhow::ensure!(owner() > 0, "Задайте SUPERUSER_ID в .env");
    let rt = tokio::runtime::Runtime::new()?;
    let (tx, ready) = tokio::sync::oneshot::channel();
    let server = rt.spawn(serve("", move |app| {
        let _ = tx.send(app);
    }));
    let Ok(a) = ready.blocking_recv() else {
        let cause = rt.block_on(server)?;
        if let Err(e) = cause {
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse)
            {
                anyhow::bail!("Порт занят. Остановите отдельный сервер или другое окно archCam.")
            }
            anyhow::bail!("Сбой запуска. Проверьте базу, .env и config/sim_scenarios.yaml")
        }
        return Ok(());
    };
    let permit = std::sync::Arc::new(());
    let mut last = Instant::now() - Duration::from_secs(10);
    loop {
        if server.is_finished() {
            anyhow::bail!("Сервер завершил работу")
        }
        match rx.recv_timeout(Duration::from_millis(190)) {
            Err(mpsc::RecvTimeoutError::Disconnected) | Ok(Job::Stop) => break,
            Err(_) => {}
            Ok(j) => {
                let refresh = matches!(j, Job::Save(..) | Job::Excel(..) | Job::Rollback);
                let ev = rt.block_on(action(&a, j));
                let reread = refresh
                    && matches!(&ev,Ok(Update::Report(s)) if s.starts_with("Расписание сохранено"))
                    || refresh && matches!(&ev, Ok(Update::Text(_)));
                out.send(ev.unwrap_or_else(|e| Update::Text(e.message)))
                    .ok();
                if reread && let Ok(v) = rt.block_on(action(&a, Job::Read)) {
                    out.send(v).ok();
                }
                last = Instant::now() - Duration::from_secs(2);
            }
        }
        if last.elapsed() >= Duration::from_millis(900) {
            let data = rt
                .block_on(snapshot(&a))
                .map_err(|e| anyhow::anyhow!(e.message))?;
            if out.send(Update::View(Box::new(data))).is_err() {
                break;
            }
            last = Instant::now();
        }
        if std::sync::Arc::strong_count(&permit) == 1
            && let Ok(mut p) = a.preview.lock()
            && let Some((ts, buf)) = p.frame.take()
            && ts >= now() - 2
        {
            let _ = out.send(Update::Picture(p.name.clone(), buf, permit.clone()));
        }
    }
    server.abort();
    drop(a);
    rt.shutdown_timeout(Duration::from_secs(2));
    Ok(())
}

#[derive(Default)]
pub(super) struct Robot {
    child: Option<Child>,
    signals: Option<Receiver<bool>>,
    pub ready: bool,
    pub status: String,
}
impl Robot {
    pub fn running(&self) -> bool {
        self.child.is_some()
    }
    pub fn start(&mut self) {
        if self.running() {
            return;
        }
        if env("TELOXIDE_TOKEN", "").is_empty() {
            self.status = "Нет токена".into();
            return;
        }
        let mut cmd = Command::new(if std::path::Path::new("python/python.exe").is_file() {
            "python/python.exe"
        } else if cfg!(windows) {
            "bot/.venv/Scripts/python.exe"
        } else {
            "bot/.venv/bin/python"
        });
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let result = cmd
            .args(["-B", "-u", "bot/main.py"])
            .env("ARCHCAM_MANAGED", "1")
            .env("PYTHONUTF8", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = result else {
            self.status = "Нужен uv sync --project bot".into();
            return;
        };
        self.status = "Подключение…".into();
        let (tx, rx) = mpsc::channel();
        let stdout = child.stdout.take().unwrap();
        thread::spawn(move || {
            let mut tg = false;
            let mut ws = false;
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if line == "ARCHCAM_READY" {
                    tg = true
                }
                if line.contains("ws_connected") {
                    ws = true
                }
                if line.contains("ws_retry") {
                    ws = false
                }
                if tx.send(tg && ws).is_err() {
                    break;
                }
            }
        });
        self.child = Some(child);
        self.signals = Some(rx)
    }
    pub fn tick(&mut self) {
        if let Some(rx) = &self.signals {
            while let Ok(ok) = rx.try_recv() {
                self.ready = ok;
                self.status = if ok {
                    "Подключён"
                } else {
                    "Подключение…"
                }
                .into();
            }
        }
        if let Some(c) = &mut self.child
            && matches!(c.try_wait(), Ok(Some(_)))
        {
            self.child = None;
            self.ready = false;
            self.signals = None;
            self.status = "Ошибка запуска · проверьте .env и сеть".into()
        }
    }
    pub fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            drop(c.stdin.take());
            for _ in 0..20 {
                if matches!(c.try_wait(), Ok(Some(_))) {
                    break;
                }
                thread::sleep(Duration::from_millis(50))
            }
            if !matches!(c.try_wait(), Ok(Some(_))) {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        self.ready = false;
        self.signals = None;
        self.status = "Остановлен".into();
    }
}
impl Drop for Robot {
    fn drop(&mut self) {
        self.stop()
    }
}
#[cfg(test)]
mod test;
