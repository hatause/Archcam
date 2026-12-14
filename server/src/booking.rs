use super::*;
use axum::extract::{Path, Query};
#[derive(Deserialize, ToSchema)]
pub struct RequestSlot {
    pub room: String,
    pub starts: i64,
    pub minutes: i64,
}
fn local(a: &Core, t: i64) -> (i64, i64) {
    let d = chrono::DateTime::from_timestamp(t, 0)
        .unwrap()
        .with_timezone(&a.tz);
    (
        d.weekday().number_from_monday() as i64,
        (d.hour() * 60 + d.minute()) as i64,
    )
}
pub fn overlaps(a: &Core, ls: &[Lesson], room: &str, start: i64, end: i64) -> bool {
    let (day, x) = local(a, start);
    let (last, y) = local(a, end - 1);
    ls.iter().any(|l| {
        l.room == room
            && ((day == l.weekday && x < l.end_min && (last != day || y >= l.start_min))
                || (day != last && l.weekday == last && y >= l.start_min))
    })
}
fn window(a: &Core, start: i64, min: i64, t: i64) -> Res<()> {
    let step = num("STEP_MIN", 10).max(1);
    if start < t
        || start > t + num("DAYS", 7) * 86400
        || min < num("MIN_MIN", 10)
        || min > num("MAX_MIN", 180).min(720)
        || min % step != 0
        || start != t && (local(a, start).1 % step != 0 || start % 60 != 0)
    {
        return Err(err(
            "out_of_window",
            "Неверная длительность или время вне доступного окна",
        ));
    }
    Ok(())
}
#[derive(Deserialize)]
pub struct Search {
    room: String,
    from: Option<i64>,
    minutes: Option<i64>,
}
#[derive(Serialize, ToSchema)]
pub struct Slots {
    pub starts: Vec<i64>,
}
#[utoipa::path(get,path="/api/v1/slots",params(("room"=String,Query),("from"=Option<i64>,Query),("minutes"=Option<i64>,Query)),responses((status=200,body=Slots)))]
pub async fn slots(State(a): State<App>, Query(q): Query<Search>) -> Res<Json<Slots>> {
    let t = now();
    let mut start = q.from.unwrap_or(t).max(t);
    let min = q.minutes.unwrap_or(80);
    let ls = sqlx::query_as(LESSONS).fetch_all(&a.db).await?;
    let busy: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT starts,ends FROM booking WHERE room=$1 AND status='active' AND ends>$2",
    )
    .bind(&q.room)
    .bind(t)
    .fetch_all(&a.db)
    .await?;
    let stat: String = sqlx::query_scalar("SELECT status FROM camera WHERE room=$1")
        .bind(&q.room)
        .fetch_optional(&a.db)
        .await?
        .ok_or_else(denied)?;
    let step = num("STEP_MIN", 10).max(1) * 60;
    let mut starts = vec![];
    for _ in 0..2016 {
        if start > t + num("DAYS", 7) * 86400 {
            break;
        }
        if window(&a, start, min, t).is_ok() && (start > t || stat == "empty") {
            let end = start + min * 60;
            if !overlaps(&a, &ls, &q.room, start, end)
                && !busy.iter().any(|(s, e)| *s < end && *e > start)
            {
                starts.push(if start == t { 0 } else { start });
                if starts.len() == 144 {
                    break;
                }
            }
        }
        start = (start / step + 1) * step;
    }
    Ok(Json(Slots { starts }))
}
#[utoipa::path(post,path="/api/v1/bookings",request_body=RequestSlot,params(("Idempotency-Key"=String,Header)),responses((status=200,body=Booking),(status=409,body=Failure)))]
pub async fn create(
    State(a): State<App>,
    Extension(u): Extension<User>,
    h: HeaderMap,
    Json(q): Json<RequestSlot>,
) -> Res<Json<Booking>> {
    let key = header(&h, "idempotency-key");
    if key.is_empty() || key.len() > 128 {
        return Err(err("key", "Нужен Idempotency-Key"));
    }
    let mut tx = write(&a).await?;
    if let Some(b) =
        sqlx::query_as::<_, Booking>("SELECT * FROM booking WHERE owner=$1 AND idem=$2")
            .bind(u.id)
            .bind(key)
            .fetch_optional(&mut *tx)
            .await?
    {
        if b.room != q.room
            || (q.starts != 0 && b.starts != q.starts)
            || (b.ends - b.starts) / 60 != q.minutes
        {
            return Err(err("key_conflict", "Ключ был использован для другой брони"));
        }
        return Ok(Json(b));
    }
    let t = now();
    let start = if q.starts == 0 { t } else { q.starts };
    window(&a, start, q.minutes, t)?;
    let end = start + q.minutes * 60;
    let state: String = sqlx::query_scalar("SELECT status FROM camera WHERE room=$1")
        .bind(&q.room)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| err("not_found", "Нет такого кабинета"))?;
    let blocked: i64 = sqlx::query_scalar("SELECT blocked FROM users WHERE id=$1")
        .bind(u.id)
        .fetch_one(&mut *tx)
        .await?;
    if blocked > t {
        return Err(err(
            "cooldown",
            &format!("После отмены пауза 5 минут. Осталось {} с", blocked - t),
        ));
    }
    if start == t && state != "empty" {
        return Err(err("unavailable", "Кабинет занят или камера недоступна"));
    }
    let ls = sqlx::query_as(LESSONS).fetch_all(&mut *tx).await?;
    if overlaps(&a, &ls, &q.room, start, end) {
        return Err(err("overlaps_schedule", "На это время назначено занятие"));
    }
    if sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM booking WHERE status='active' AND room=$1 AND starts<$2 AND ends>$3",
    )
    .bind(&q.room)
    .bind(end)
    .bind(start)
    .fetch_one(&mut *tx)
    .await?
        > 0
    {
        return Err(err("slot_conflict", "Это время уже забронировали"));
    }
    if sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM booking WHERE status='active' AND owner=$1 AND ends>$2",
    )
    .bind(u.id)
    .bind(t)
    .fetch_one(&mut *tx)
    .await?
        >= num("ACTIVE_LIMIT", 1)
    {
        return Err(err(
            "limit_reached",
            "Уже есть активная бронь. Откройте /mybook",
        ));
    }
    let b:Booking=sqlx::query_as("INSERT INTO booking(id,room,owner,starts,ends,status,changed,idem) SELECT COALESCE(MAX(id),0)+1,$1,$2,$3,$4,'active',$5,$6 FROM booking RETURNING *").bind(&q.room).bind(u.id).bind(start).bind(end).bind(t).bind(key).fetch_one(&mut *tx).await?;
    emit(&mut tx, "booking_created", &b.room, u.id, b.id, &state, 0.).await?;
    tx.commit().await?;
    Ok(Json(b))
}
#[derive(Deserialize)]
pub struct List {
    pub all: Option<bool>,
}
#[utoipa::path(get,path="/api/v1/bookings",params(("all"=Option<bool>,Query)),responses((status=200,body=[Booking])))]
pub async fn list(
    State(a): State<App>,
    Extension(u): Extension<User>,
    Query(q): Query<List>,
) -> Res<Json<Vec<Booking>>> {
    let id = if q.all == Some(true) {
        u.admin()?;
        0
    } else {
        u.id
    };
    Ok(Json(sqlx::query_as("SELECT * FROM booking WHERE status='active' AND ends>$1 AND (owner=$2 OR $2=0) ORDER BY starts").bind(now()).bind(id).fetch_all(&a.db).await?))
}
#[utoipa::path(post,path="/api/v1/bookings/{id}/{action}",params(("id"=i64,Path),("action"=String,Path)),responses((status=200,body=Booking)))]
pub async fn change(
    State(a): State<App>,
    Extension(u): Extension<User>,
    Path((id, action)): Path<(i64, String)>,
) -> Res<Json<Booking>> {
    let mut tx = write(&a).await?;
    let t = now();
    let b: Booking =
        sqlx::query_as("SELECT * FROM booking WHERE id=$1 AND status='active' AND ends>$2")
            .bind(id)
            .bind(t)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| err("inactive", "Бронь завершена"))?;
    if b.owner != u.id {
        u.admin()?
    }
    match action.as_str() {
        "cancel" => {
            let why = if b.owner == u.id {
                sqlx::query("UPDATE users SET blocked=$1 WHERE id=$2")
                    .bind(t + 300)
                    .bind(u.id)
                    .execute(&mut *tx)
                    .await?;
                "self"
            } else {
                "admin"
            };
            sqlx::query("UPDATE booking SET status='cancelled',reason=$1,changed=$2 WHERE id=$3")
                .bind(why)
                .bind(t)
                .bind(id)
                .execute(&mut *tx)
                .await?;
            emit(&mut tx, "booking_cancelled", &b.room, b.owner, id, why, 0.).await?;
        }
        "extend"
            if b.warned == 1
                && b.extended == 0
                && b.arrived == 0
                && t < b.starts + num("NO_SHOW_SEC", 720) =>
        {
            sqlx::query("UPDATE booking SET extended=1,changed=$1 WHERE id=$2")
                .bind(t)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        _ => return Err(err("extension", "Отсрочка недоступна")),
    }
    let updated = sqlx::query_as("SELECT * FROM booking WHERE id=$1")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(updated))
}
pub async fn tick(a: &Core) -> Res<()> {
    let mut tx = write(a).await?;
    let t = now();
    sqlx::query(
        "UPDATE booking SET status='completed',changed=$1 WHERE status='active' AND ends<=$1",
    )
    .bind(t)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO observations(minute,room,busy) SELECT $1,room,CASE WHEN status='occupied' THEN 1 ELSE 0 END FROM camera WHERE status<>'unknown' AND seen>$2 ON CONFLICT(minute,room) DO UPDATE SET busy=1 WHERE observations.busy=0 AND excluded.busy=1").bind(t/60).bind(t-num("OFFLINE_SEC",10)).execute(&mut *tx).await?;
    if t % 3600 == 0 {
        sqlx::query("DELETE FROM observations WHERE minute<$1")
            .bind(t / 60 - 40320)
            .execute(&mut *tx)
            .await?;
    }
    let ls = sqlx::query_as(LESSONS).fetch_all(&mut *tx).await?;
    for c in sqlx::query_as::<_, Room>(ROOMS).fetch_all(&mut *tx).await? {
        let mut busy = c.status != "empty"
            || c.people != 0
            || t - c.seen >= num("OFFLINE_SEC", 10)
            || overlaps(a, &ls, &c.name, t, t + 1);
        for b in
            sqlx::query_as::<_, Booking>("SELECT * FROM booking WHERE status='active' AND room=$1")
                .bind(&c.name)
                .fetch_all(&mut *tx)
                .await?
        {
            if b.starts > t {
                if b.starts - t <= num("REMIND_SEC", 600) && b.reminded == 0 {
                    emit(
                        &mut tx,
                        "booking_reminder",
                        &c.name,
                        b.owner,
                        b.id,
                        &c.status,
                        c.confidence,
                    )
                    .await?;
                    sqlx::query("UPDATE booking SET reminded=1 WHERE id=$1")
                        .bind(b.id)
                        .execute(&mut *tx)
                        .await?;
                }
                continue;
            }
            if c.status == "occupied" && b.arrived == 0 {
                sqlx::query("UPDATE booking SET arrived=1 WHERE id=$1")
                    .bind(b.id)
                    .execute(&mut *tx)
                    .await?;
            }
            let deadline = b.starts + num("NO_SHOW_SEC", 720) + b.extended * num("EXTEND_SEC", 300);
            if !busy
                && b.arrived == 0
                && c.since <= b.starts
                && c.detector != "motion_low_reliability"
                && t >= deadline - num("WARN_SEC", 180)
            {
                if b.warned == 0 {
                    emit(
                        &mut tx,
                        "booking_warning",
                        &c.name,
                        b.owner,
                        b.id,
                        "empty",
                        c.confidence,
                    )
                    .await?;
                    sqlx::query("UPDATE booking SET warned=1 WHERE id=$1")
                        .bind(b.id)
                        .execute(&mut *tx)
                        .await?;
                } else if t >= deadline {
                    sqlx::query("UPDATE booking SET status='auto_released',reason='no_show',changed=$1 WHERE id=$2").bind(t).bind(b.id).execute(&mut *tx).await?;
                    emit(
                        &mut tx,
                        "booking_auto_released",
                        &c.name,
                        b.owner,
                        b.id,
                        "empty",
                        c.confidence,
                    )
                    .await?;
                    continue;
                }
            }
            busy = true;
        }
        if !busy {
            for id in sqlx::query_scalar::<_, i64>(
                "DELETE FROM subscription WHERE room=$1 RETURNING recipient",
            )
            .bind(&c.name)
            .fetch_all(&mut *tx)
            .await?
            {
                emit(&mut tx, "room_free", &c.name, id, 0, "empty", c.confidence).await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}
