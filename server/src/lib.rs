mod booking;
mod cameras;
mod events;
mod excel;
#[cfg(feature = "desktop")]
pub mod gui;
use axum::{
    Extension, Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{Datelike, Timelike, Utc};
use events::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{Any, AnyPool, FromRow, Transaction};
use std::sync::Arc;
use utoipa::{OpenApi, ToSchema};
type Tx = Transaction<'static, Any>;
type App = Arc<Core>;
type Res<T> = Result<T, Failure>;
struct Core {
    controls: cameras::Controls,
    #[cfg(feature = "desktop")]
    preview: std::sync::Mutex<gui::Preview>,
    db: AnyPool,
    token: String,
    tz: chrono_tz::Tz,
    config: Config,
}
#[derive(Deserialize)]
struct Config {
    buildings: Vec<String>,
    rooms: i64,
    period: i64,
    offset: i64,
    steps: Vec<(i64, i64)>,
    sources: std::collections::HashMap<String, String>,
}
fn bot_link(username: &str) -> Option<String> {
    let name = username.trim().strip_prefix('@').unwrap_or(username.trim());
    if !(5..=32).contains(&name.len())
        || !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        || !name.to_ascii_lowercase().ends_with("bot")
    {
        return None;
    }
    Some(format!("https://t.me/{name}"))
}

fn telegram_link() -> Option<String> {
    bot_link(&std::env::var("TELEGRAM_BOT_USERNAME").ok()?)
}

fn board_page(link: Option<String>) -> String {
    let button = link.map_or_else(String::new, |url| {
        format!(r#"<a href="{url}">Забронировать в Telegram ↗</a>"#)
    });
    include_str!("index.html").replace("<!-- telegram -->", &button)
}

#[test]
fn board_only_links_to_configured_bot() {
    for bad in [
        "",
        "user",
        "12:token",
        "room_bot/abc",
        "x\" onclick=\"bot",
        "я_bot",
    ] {
        assert!(!board_page(bot_link(bad)).contains("t.me/"));
    }
    assert!(board_page(bot_link(" @Rooms_Bot ")).contains("https://t.me/Rooms_Bot"));
}

fn now() -> i64 {
    Utc::now().timestamp()
}
fn env(k: &str, d: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| d.into())
}
fn num(k: &str, d: i64) -> i64 {
    env(k, "").parse().unwrap_or(d)
}
#[derive(Debug, Serialize, ToSchema)]
struct Failure {
    code: String,
    message: String,
}
fn err(code: &str, message: &str) -> Failure {
    Failure {
        code: code.into(),
        message: message.into(),
    }
}
impl From<sqlx::Error> for Failure {
    fn from(e: sqlx::Error) -> Self {
        tracing::error!("{e}");
        err("db", "Ошибка базы данных")
    }
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (
            match self.code.as_str() {
                "forbidden" => StatusCode::FORBIDDEN,
                "db" => StatusCode::INTERNAL_SERVER_ERROR,
                "cooldown" => StatusCode::TOO_MANY_REQUESTS,
                _ => StatusCode::CONFLICT,
            },
            Json(self),
        )
            .into_response()
    }
}
#[derive(Clone, Serialize, ToSchema, FromRow)]
struct User {
    id: i64,
    role: String,
    blocked: i64,
    preferred: String,
}
impl User {
    fn admin(&self) -> Res<()> {
        if self.role == "admin" {
            Ok(())
        } else {
            Err(denied())
        }
    }
}
fn denied() -> Failure {
    err("forbidden", "Недостаточно прав")
}
fn header<'a>(h: &'a HeaderMap, k: &str) -> &'a str {
    h.get(k).and_then(|s| s.to_str().ok()).unwrap_or("")
}
async fn auth(State(a): State<App>, mut req: Request, next: Next) -> Res<Response> {
    let h = req.headers();
    if header(h, "authorization") != format!("Bearer {}", a.token) {
        return Err(denied());
    }
    let id = header(h, "x-telegram-user-id")
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0)
        .ok_or_else(denied)?;
    let user = account(&a, id).await?;
    req.extensions_mut().insert(user);
    Ok(next.run(req).await)
}
async fn account(a: &Core, id: i64) -> Res<User> {
    let role = if num("SUPERUSER_ID", 0) == id {
        "admin"
    } else if env("TEACHER_IDS", "")
        .split(',')
        .any(|s| s.trim() == id.to_string())
    {
        "teacher"
    } else {
        "student"
    };
    sqlx::query("INSERT INTO users(id,role) VALUES($1,$2) ON CONFLICT(id) DO UPDATE SET role=excluded.role WHERE users.role IN ('student','admin','teacher') AND users.role<>excluded.role")
        .bind(id)
        .bind(role)
        .execute(&a.db)
        .await?;
    let user: User = sqlx::query_as("SELECT * FROM users WHERE id=$1")
        .bind(id)
        .fetch_one(&a.db)
        .await?;
    if !["student", "teacher", "admin"].contains(&user.role.as_str()) {
        return Err(denied());
    }
    Ok(user)
}
#[derive(Serialize, ToSchema, FromRow)]
struct Room {
    name: String,
    campus: String,
    floor: i64,
    capacity: i64,
    source: String,
    status: String,
    people: i64,
    confidence: f64,
    seen: i64,
    fps: f64,
    detector: String,
    since: i64,
}
#[derive(Serialize, Deserialize, ToSchema, FromRow, Clone)]
struct Lesson {
    room: String,
    weekday: i64,
    start_min: i64,
    end_min: i64,
    subject: String,
    teacher: String,
    cohort: String,
}
#[derive(Serialize, ToSchema, FromRow, Clone)]
struct Booking {
    id: i64,
    room: String,
    owner: i64,
    starts: i64,
    ends: i64,
    status: String,
    reason: String,
    changed: i64,
    arrived: i64,
    extended: i64,
    reminded: i64,
    warned: i64,
}
#[derive(Serialize, ToSchema)]
struct Dashboard {
    buildings: Vec<String>,
    rooms: Vec<Room>,
    lessons: Vec<Lesson>,
    busy: Vec<(String, i64, i64)>,
    user: User,
    clock: i64,
    timezone: String,
}
const ROOMS: &str = "SELECT r.*,c.* FROM room r JOIN camera c ON r.name=c.room ORDER BY r.name";
const LESSONS: &str =
    "SELECT * FROM schedule_entry WHERE version=(SELECT version FROM guard WHERE id=1)";
#[utoipa::path(get,path="/api/v1/rooms",responses((status=200,body=Dashboard)))]
async fn rooms(State(a): State<App>, Extension(user): Extension<User>) -> Res<Json<Dashboard>> {
    Ok(Json(Dashboard {
        buildings: a.config.buildings.clone(),
        rooms: sqlx::query_as(ROOMS).fetch_all(&a.db).await?,
        lessons: sqlx::query_as(LESSONS).fetch_all(&a.db).await?,
        busy: sqlx::query_as(
            "SELECT room,starts,ends FROM booking WHERE status='active' AND ends>$1",
        )
        .bind(now())
        .fetch_all(&a.db)
        .await?,
        user,
        clock: now(),
        timezone: a.tz.to_string(),
    }))
}
async fn seed(a: &Core) -> anyhow::Result<()> {
    let mut tx = a.db.begin().await?;
    for (i, b) in a.config.buildings.iter().enumerate() {
        sqlx::query("INSERT INTO building VALUES($1) ON CONFLICT DO NOTHING")
            .bind(b)
            .execute(&mut *tx)
            .await?;
        for j in 1..=a.config.rooms {
            let floor = i as i64 + 1;
            let name = format!("{b}-{}", floor * 100 + j);
            sqlx::query("INSERT INTO room VALUES($1,$2,$3,30) ON CONFLICT DO NOTHING")
                .bind(&name)
                .bind(b)
                .bind(floor)
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO camera VALUES($1,'simulator','unknown',0,0.0,0,0.0,'none',0) ON CONFLICT DO NOTHING").bind(name).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}
#[derive(Serialize, ToSchema)]
struct AdminInfo {
    audience: Vec<i64>,
    events: Vec<Event>,
}
#[utoipa::path(get,path="/api/v1/admin",responses((status=200,body=AdminInfo)))]
async fn info(State(a): State<App>, Extension(u): Extension<User>) -> Res<Json<AdminInfo>> {
    u.admin()?;
    Ok(Json(AdminInfo {
        audience: sqlx::query_scalar(
            "SELECT id FROM users WHERE role IN ('admin','teacher','student')",
        )
        .fetch_all(&a.db)
        .await?,
        events: sqlx::query_as("SELECT * FROM events ORDER BY id DESC LIMIT 100")
            .fetch_all(&a.db)
            .await?,
    }))
}
#[utoipa::path(post,path="/api/v1/profile/{action}/{value}",params(("action"=String,Path),("value"=String,Path)),responses((status=200,body=String)))]
async fn profile(
    State(a): State<App>,
    Extension(u): Extension<User>,
    axum::extract::Path((action, value)): axum::extract::Path<(String, String)>,
) -> Res<Json<String>> {
    match action.as_str() {
        "subscribe" => {
            if sqlx::query_scalar::<_, String>("SELECT name FROM room WHERE name=$1")
                .bind(&value)
                .fetch_optional(&a.db)
                .await?
                .is_none()
            {
                return Err(denied());
            }
            sqlx::query("INSERT INTO subscription VALUES($1,$2) ON CONFLICT DO NOTHING")
                .bind(&value)
                .bind(u.id)
                .execute(&a.db)
                .await?;
        }
        "default" if a.config.buildings.contains(&value) => {
            sqlx::query("UPDATE users SET preferred=$1 WHERE id=$2")
                .bind(&value)
                .bind(u.id)
                .execute(&a.db)
                .await?;
        }
        _ => return Err(denied()),
    }
    Ok(Json(value))
}
async fn board(State(a): State<App>) -> Res<Json<serde_json::Value>> {
    let t = now();
    let ls = sqlx::query_as(LESSONS).fetch_all(&a.db).await?;
    let booked: Vec<String> = sqlx::query_scalar(
        "SELECT room FROM booking WHERE status='active' AND starts<=$1 AND ends>$1",
    )
    .bind(t)
    .fetch_all(&a.db)
    .await?;
    let mut result = vec![];
    let mut demo = false;
    for c in sqlx::query_as::<_, Room>(ROOMS).fetch_all(&a.db).await? {
        demo |= c.source == "simulator";
        let (code, label) = if booking::overlaps(&a, &ls, &c.name, t, t + 1) {
            (2, "Занятие")
        } else if booked.contains(&c.name) {
            (2, "Бронь")
        } else {
            match c.status.as_str() {
                "occupied" => (2, "Занято"),
                "empty" => (1, "Свободно"),
                _ => (0, "Нет данных"),
            }
        };
        result.push(json!({"name":c.name,"capacity":c.capacity,"floor":c.floor,"campus":c.campus,"code":code,"label":label}));
    }
    Ok(Json(
        json!({"rooms":result,"demo":demo,"time":Utc::now().with_timezone(&a.tz).format("%H:%M:%S").to_string()}),
    ))
}
#[derive(OpenApi)]
#[openapi(
    paths(
        info,
        profile,
        booking::create,
        booking::slots,
        booking::list,
        booking::change,
        excel::import,
        excel::rollback,
        excel::report,
        rooms,
        events::stream,
        cameras::debug
    ),
    components(schemas(Failure, Booking, Room, Lesson, Dashboard, User))
)]
struct Api;
#[tokio::main]
pub async fn cli() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt::init();
    let cmd = std::env::args().nth(1).unwrap_or_default();
    if cmd == "schema" {
        println!("{}", Api::openapi().to_pretty_json()?);
        return Ok(());
    }
    sqlx::any::install_default_drivers();
    serve(&cmd, |_| {}).await
}
async fn serve(cmd: &str, ready: impl FnOnce(App)) -> anyhow::Result<()> {
    let listener = if cmd == "seed" {
        None
    } else {
        Some(tokio::net::TcpListener::bind(env("CAMPUS_BIND", "127.0.0.1:8090")).await?)
    };
    let db = sqlx::any::AnyPoolOptions::new()
        .max_connections(6)
        .connect(&env("CAMPUS_DB", "sqlite://campus.db?mode=rwc"))
        .await?;
    for statement in concat!(
        include_str!("../migrations/001.sql"),
        include_str!("../migrations/002.sql")
    )
    .split(';')
    .filter(|s| !s.trim().is_empty())
    {
        sqlx::query(statement).execute(&db).await?;
    }
    let a = Arc::new(Core {
        controls: Default::default(),
        #[cfg(feature = "desktop")]
        preview: Default::default(),
        db,
        token: env("INTERNAL_API_TOKEN", ""),
        tz: env("TIMEZONE", "Asia/Almaty").parse()?,
        config: serde_json::from_str(&std::fs::read_to_string(env(
            "SCENARIOS",
            "config/sim_scenarios.yaml",
        ))?)?,
    });
    anyhow::ensure!(
        a.config.period > 0 && a.config.rooms > 0 && !a.config.buildings.is_empty(),
        "Проверьте настройки симулятора"
    );
    anyhow::ensure!(
        num("STEP_MIN", 10) > 0
            && num("NO_SHOW_SEC", 720) > num("WARN_SEC", 180)
            && num("OFFLINE_SEC", 10) > 0,
        "Проверьте длительности"
    );
    seed(&a).await?;
    if cmd == "seed" {
        return Ok(());
    }
    anyhow::ensure!(
        a.token.len() >= 24,
        "INTERNAL_API_TOKEN: минимум 24 символа"
    );
    cameras::start(&a)
        .await
        .map_err(|e| anyhow::anyhow!(e.message))?;
    let ticker = a.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = booking::tick(&ticker).await {
                tracing::error!("{e:?}")
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
    use axum::routing::post;
    let private = Router::new()
        .route("/api/v1/bookings", get(booking::list).post(booking::create))
        .route("/api/v1/bookings/{id}/{action}", post(booking::change))
        .route("/api/v1/slots", get(booking::slots))
        .route("/api/v1/admin", get(info))
        .route("/api/v1/profile/{action}/{value}", post(profile))
        .route(
            "/api/v1/schedule/import",
            post(excel::import).layer(axum::extract::DefaultBodyLimit::max(5100000)),
        )
        .route("/api/v1/schedule/report", get(excel::report))
        .route("/api/v1/schedule/rollback", post(excel::rollback))
        .route("/ws/events", get(events::stream))
        .route("/api/v1/debug", axum::routing::post(cameras::debug))
        .route("/api/v1/rooms", get(rooms))
        .layer(middleware::from_fn_with_state(a.clone(), auth));
    let router = Router::new()
        .route(
            "/",
            get(|| async { axum::response::Html(board_page(telegram_link())) }),
        )
        .route("/board", get(board))
        .route("/health", get(|| async { "ok" }))
        .route("/openapi.json", get(|| async { Json(Api::openapi()) }))
        .merge(private)
        .with_state(a.clone())
        .layer(tower_http::trace::TraceLayer::new_for_http());
    let l = listener.unwrap();
    ready(a);
    tracing::info!("http://{}", l.local_addr()?);
    axum::serve(l, router).await?;
    Ok(())
}
