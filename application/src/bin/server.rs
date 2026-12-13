use aitutor::*;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Transaction};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone)]
struct App {
    db: PgPool,
    frames: Arc<Mutex<HashMap<String, (Instant, Bytes)>>>,
}
type Err = (StatusCode, String);
type Res<T> = Result<T, Err>;
fn bad(s: &str) -> Err {
    (StatusCode::BAD_REQUEST, s.into())
}
fn conflict() -> Err {
    (
        StatusCode::CONFLICT,
        "Занято, данные камеры устарели или есть пересечение с расписанием".into(),
    )
}
fn db(e: sqlx::Error) -> Err {
    if e.as_database_error()
        .and_then(|d| d.code())
        .is_some_and(|s| s == "P0500")
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "После отмены нужно подождать 5 минут".into(),
        );
    }
    if e.as_database_error().and_then(|d| d.constraint()) == Some("bookings_one_per_owner") {
        return (StatusCode::CONFLICT,"У вас уже есть активная бронь. Дождитесь её окончания или отмените её перед новой заявкой.".into());
    }
    if e.as_database_error()
        .and_then(|d| d.code())
        .is_some_and(|c| c == "23P01")
    {
        return conflict();
    }
    eprintln!("DB: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Ошибка БД".into())
}
fn key(h: &HeaderMap, k: &str) -> bool {
    h.get("authorization")
        .is_some_and(|v| v == format!("Bearer {}", env(k)).as_str())
}
fn deny() -> Err {
    (StatusCode::FORBIDDEN, "Нет доступа".into())
}
fn actor(h: &HeaderMap) -> Res<String> {
    if key(h, "BOT_KEY") {
        let id = h
            .get("x-user")
            .and_then(|x| x.to_str().ok()?.parse::<u64>().ok())
            .ok_or_else(deny)?;
        return Ok(format!("tg:{id}"));
    }
    if key(h, "ADMIN_KEY") {
        return Ok("admin".into());
    }
    if key(h, "DESKTOP_KEY") {
        return Ok("desk".into());
    }
    Err(deny())
}
fn admin(h: &HeaderMap) -> Res<()> {
    if key(h, "ADMIN_KEY")
        || (key(h, "BOT_KEY")
            && std::env::var("SUPERUSER_ID")
                .ok()
                .is_some_and(|id| !id.is_empty() && actor(h).ok() == Some(format!("tg:{id}"))))
    {
        Ok(())
    } else {
        Err(deny())
    }
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Filter {
    room: String,
    campus: String,
    minutes: i32,
    free: bool,
}
async fn rooms(
    State(a): State<App>,
    h: HeaderMap,
    Query(q): Query<Filter>,
) -> Res<Json<Vec<Room>>> {
    let who = actor(&h)?;
    let mut rows:Vec<Room>=sqlx::query_as("SELECT v.*,c.fault,coalesce(ceil(extract(epoch from u.blocked_until-statement_timestamp()))::int,0) as wait_seconds,
 CASE WHEN $2='admin' THEN b.id END active_id,b.arrived,to_char(b.starts AT TIME ZONE 'Asia/Almaty','HH24:MI') started
 FROM availability(statement_timestamp(),$1,$2) v LEFT JOIN camera_occupancy c ON c.room=v.name LEFT JOIN users u ON u.id=$2
 LEFT JOIN bookings b ON b.room=v.name AND b.cancelled IS NULL AND b.starts<=statement_timestamp() AND b.ends>statement_timestamp()
 WHERE (NOT $3 OR (v.free AND c.fault IS NULL)) ORDER BY (campus=$4) DESC,name")
 .bind(q.minutes.clamp(1,180)).bind(who).bind(q.free).bind(q.campus).fetch_all(&a.db).await.map_err(db)?;
    for r in &mut rows {
        if r.fault.is_some() {
            r.free = false;
            r.camera = None;
        }
        r.wait_seconds = r.wait_seconds.max(0);
    }
    Ok(Json(rows))
}
async fn lock(tx: &mut Transaction<'_, Postgres>, name: &str) -> Res<()> {
    sqlx::query_scalar::<_, String>("SELECT name FROM rooms WHERE name=$1 FOR UPDATE")
        .bind(name)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| bad("Неизвестный кабинет"))?;
    Ok(())
}
async fn book(State(a): State<App>, h: HeaderMap, Json(q): Json<Filter>) -> Res<Json<Value>> {
    let who = actor(&h)?;
    if !(1..=180).contains(&q.minutes) {
        return Err(bad("Длительность 1–180 минут"));
    }
    let mut tx = a.db.begin().await.map_err(db)?;
    lock(&mut tx, &q.room).await?;
    sqlx::query("INSERT INTO users VALUES($1) ON CONFLICT DO NOTHING")
        .bind(&who)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let wait=sqlx::query_scalar::<_,i32>("SELECT coalesce(ceil(extract(epoch from blocked_until-clock_timestamp()))::int,0) FROM users WHERE id=$1 FOR UPDATE").bind(&who).fetch_one(&mut *tx).await.map_err(db)?;
    if wait > 0 {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            format!(
                "После отмены новая бронь через {} мин {} сек.",
                wait / 60,
                wait % 60
            ),
        ));
    }
    let id=sqlx::query_scalar::<_,i64>("INSERT INTO bookings(room,owner,starts,ends) SELECT name,$1,statement_timestamp(),statement_timestamp()+make_interval(mins=>$2) FROM availability(statement_timestamp(),$2,$1) WHERE name=$3 AND free AND NOT EXISTS(SELECT 1 FROM camera_occupancy WHERE room=$3 AND fault IS NOT NULL) RETURNING id")
 .bind(who).bind(q.minutes).bind(q.room).fetch_optional(&mut *tx).await.map_err(db)?.ok_or_else(conflict)?;
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"id":id})))
}
async fn cancel(
    State(a): State<App>,
    h: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Res<Json<Value>> {
    let mut tx = a.db.begin().await.map_err(db)?;
    let who = actor(&h)?;
    sqlx::query("SELECT id FROM users WHERE id=$1 FOR UPDATE")
        .bind(&who)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let n=sqlx::query("UPDATE bookings SET cancelled=clock_timestamp(),reason='self' WHERE id=$1 AND owner=$2 AND cancelled IS NULL AND ends>clock_timestamp()").bind(id).bind(who).execute(&mut *tx).await.map_err(db)?.rows_affected();
    if n == 0 {
        return Err(bad("Активная бронь не найдена"));
    }
    tx.commit().await.map_err(db)?;
    Ok(Json(json!({"cancelled":id})))
}
async fn schedule(State(a): State<App>, h: HeaderMap) -> Res<Json<Vec<Lesson>>> {
    actor(&h)?;
    Ok(Json(
        sqlx::query_as("SELECT * FROM schedule_entries ORDER BY weekday,start_min,room")
            .fetch_all(&a.db)
            .await
            .map_err(db)?,
    ))
}
#[derive(Deserialize)]
struct Import {
    entries: Vec<Lesson>,
    #[serde(default)]
    preview: bool,
}
async fn import(State(a): State<App>, h: HeaderMap, Json(input): Json<Import>) -> Res<Json<Value>> {
    admin(&h)?;
    let n = input.entries.len();
    if n == 0 || n > 10000 {
        return Err(bad("Нужно от 1 до 10000 строк"));
    }
    let mut tx = a.db.begin().await.map_err(db)?;
    sqlx::query("LOCK TABLE rooms IN EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    sqlx::query("DELETE FROM schedule_entries")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    for (i, l) in input.entries.iter().enumerate() {
        let name = l.room.trim();
        if name.is_empty()
            || name.chars().count() > 64
            || l.subject.trim().is_empty()
            || !(1..=7).contains(&l.weekday)
            || l.start_min < 0
            || l.end_min > 1440
            || l.start_min >= l.end_min
        {
            return Err(bad(&format!("Неверная запись {}", i + 1)));
        }
        let campus: String = name.chars().take_while(|c| c.is_alphabetic()).collect();
        sqlx::query("INSERT INTO rooms(name,campus) VALUES($1,$2) ON CONFLICT DO NOTHING")
            .bind(name)
            .bind(campus)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        sqlx::query("INSERT INTO schedule_entries VALUES($1,$2,$3,$4,$5,$6)")
            .bind(name)
            .bind(l.weekday)
            .bind(l.start_min)
            .bind(l.end_min)
            .bind(&l.subject)
            .bind(&l.teacher)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                let (mut code, msg) = db(e);
                if code == StatusCode::CONFLICT {
                    code = StatusCode::BAD_REQUEST
                }
                (code, format!("Запись {} · {} · {}", i + 1, name, msg))
            })?;
    }
    if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM lessons(statement_timestamp()) l JOIN bookings b ON b.room=l.room AND b.cancelled IS NULL AND b.ends>statement_timestamp() AND b.starts<l.e AND l.s<b.ends AND l.e>statement_timestamp())").fetch_one(&mut *tx).await.map_err(db)?{return Err(conflict())}
    if input.preview {
        tx.rollback().await.map_err(db)?
    } else {
        tx.commit().await.map_err(db)?
    }
    Ok(Json(json!({"count":n,"preview":input.preview})))
}
#[derive(Deserialize)]
struct Threshold {
    room: String,
    threshold: f32,
}
async fn threshold(
    State(a): State<App>,
    h: HeaderMap,
    Json(q): Json<Threshold>,
) -> Res<Json<Value>> {
    admin(&h)?;
    if !(0.1..=0.95).contains(&q.threshold) {
        return Err(bad("Порог 0.1–0.95"));
    }
    let n = sqlx::query("UPDATE rooms SET threshold=$1 WHERE name=$2")
        .bind(q.threshold)
        .bind(q.room)
        .execute(&a.db)
        .await
        .map_err(db)?
        .rows_affected();
    if n == 0 {
        return Err(bad("Нет комнаты"));
    }
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
struct Observation {
    room: String,
    present: i16,
    confidence: f32,
    seen: DateTime<Utc>,
    fault: Option<String>,
}
async fn camera(
    State(a): State<App>,
    h: HeaderMap,
    Query(q): Query<Observation>,
    frame: Bytes,
) -> Res<Json<Value>> {
    if !key(&h, "CAMERA_KEY") {
        return Err(deny());
    }
    if !(0..=1).contains(&q.present)
        || !(0.0..=1.0).contains(&q.confidence)
        || frame.len() > 300000
        || !frame.starts_with(&[255, 216])
    {
        return Err(bad("Некорректный кадр"));
    }
    let mut tx = a.db.begin().await.map_err(db)?;
    lock(&mut tx, &q.room).await?;
    let n=sqlx::query("INSERT INTO camera_occupancy AS c(room,present,confidence,seen,fault) SELECT $1,$2,$3,$4::timestamptz,$5 WHERE $4 BETWEEN clock_timestamp()-interval '15 seconds' AND clock_timestamp()+interval '2 seconds' ON CONFLICT(room) DO UPDATE SET fault=excluded.fault,present=excluded.present,confidence=excluded.confidence,seen=excluded.seen WHERE excluded.seen>c.seen")
 .bind(&q.room).bind(q.present).bind(q.confidence).bind(q.seen).bind(q.fault.filter(|f|!f.is_empty())).execute(&mut *tx).await.map_err(db)?.rows_affected();
    if n == 0 {
        return Err(bad("Устаревший кадр"));
    }
    let t = sqlx::query_scalar::<_, f32>("SELECT threshold FROM rooms WHERE name=$1")
        .bind(&q.room)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    let mut frames = a.frames.lock().await;
    tx.commit().await.map_err(db)?;
    frames.insert(q.room, (Instant::now(), frame));
    Ok(Json(json!({"threshold":t})))
}
async fn frame(
    State(a): State<App>,
    h: HeaderMap,
    Query(q): Query<Filter>,
) -> Res<impl axum::response::IntoResponse> {
    if !key(&h, "ADMIN_KEY") {
        return Err(deny());
    }
    let mut frames = a.frames.lock().await;
    frames.retain(|_, v| v.0.elapsed() < Duration::from_secs(20));
    let img = frames
        .get(&q.room)
        .ok_or_else(|| bad("Нет потока"))?
        .1
        .clone();
    Ok((
        [
            ("content-type", "image/jpeg"),
            ("cache-control", "no-store"),
        ],
        img,
    ))
}
async fn release(
    State(a): State<App>,
    h: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Res<Json<Value>> {
    if !key(&h, "ADMIN_KEY") {
        return Err(deny());
    }
    let n=sqlx::query("UPDATE bookings SET cancelled=clock_timestamp(),reason=CASE WHEN owner='admin' THEN 'self' ELSE 'admin' END WHERE id=$1 AND cancelled IS NULL AND ends>clock_timestamp()").bind(id).execute(&a.db).await.map_err(db)?.rows_affected();
    if n == 0 {
        return Err(bad("Бронь уже завершена"));
    }
    Ok(Json(json!({"released":id})))
}
async fn stats(
    State(a): State<App>,
    h: HeaderMap,
    Query(q): Query<Filter>,
) -> Res<Json<Vec<(i32, i32, i64, i64)>>> {
    admin(&h)?;
    Ok(Json(sqlx::query_as("SELECT extract(isodow FROM minute AT TIME ZONE 'Asia/Almaty')::int,extract(hour FROM minute AT TIME ZONE 'Asia/Almaty')::int,count(*) FILTER(WHERE occupied),count(*) FROM activity WHERE minute>now()-interval '28 days' AND ($1='' OR room=$1) GROUP BY 1,2").bind(q.room).fetch_all(&a.db).await.map_err(db)?))
}
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let mut unique = std::collections::HashSet::new();
    for name in ["ADMIN_KEY", "BOT_KEY", "DESKTOP_KEY", "CAMERA_KEY"] {
        anyhow::ensure!(unique.insert(env(name)), "Duplicate credentials");
        anyhow::ensure!(env(name).len() >= 24, "Short {name}")
    }
    let pool = PgPool::connect(&env("DATABASE_URL")).await?;
    sqlx::migrate!().run(&pool).await?;
    let cache = Arc::new(Mutex::new(HashMap::<String, (Instant, Bytes)>::new()));
    let cleaner = cache.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            cleaner
                .lock()
                .await
                .retain(|_, v| v.0.elapsed() < Duration::from_secs(20));
        }
    });
    let db = pool.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e)=sqlx::query("SELECT cleanup_room(room) FROM bookings WHERE cancelled IS NULL AND ends>now() AND NOT arrived AND starts<=now()-interval '12 min' ORDER BY room").execute(&db).await{eprintln!("cleanup {e}")}
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
    let app = Router::new()
        .route("/release/{id}", post(release))
        .route("/analytics", get(stats))
        .route("/health", get(|| async { "ok" }))
        .route("/rooms", get(rooms))
        .route("/bookings", post(book))
        .route("/bookings/{id}", axum::routing::delete(cancel))
        .route("/schedule", get(schedule).post(import))
        .route("/threshold", post(threshold))
        .route("/camera", post(camera))
        .route("/frame", get(frame))
        .with_state(App {
            db: pool,
            frames: cache,
        });
    let socket = tokio::net::TcpListener::bind(
        std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:8088".into()),
    )
    .await?;
    axum::serve(socket, app).await?;
    Ok(())
}
