use super::{
    App, Booking, Deserialize, Extension, Json, Lesson, Res, Serialize, State, ToSchema, User,
    emit, err, now, write,
};
use anyhow::{Context, Result, ensure};
use calamine::{Data, Reader, open_workbook_auto_from_rs};
use std::io::Cursor;
fn day(s: &str) -> Option<usize> {
    let s = s.trim().to_lowercase();
    [
        "пн понедельник mon monday 1",
        "вт вторник tue tuesday 2",
        "ср среда wed wednesday 3",
        "чт четверг thu thursday 4",
        "пт пятница fri friday 5",
        "сб суббота sat saturday 6",
        "вс воскресенье sun sunday 7",
    ]
    .iter()
    .position(|v| v.split_whitespace().any(|x| x == s))
    .map(|i| i + 1)
}
fn mins(s: &str) -> Option<i32> {
    let (h, m) = s.trim().split_once(':')?;
    let h: i32 = h.parse().ok()?;
    let m: i32 = m.parse().ok()?;
    ((0..24).contains(&h) && (0..60).contains(&m) || h == 24 && m == 0).then_some(h * 60 + m)
}
fn clock(c: &Data) -> Option<i32> {
    let v = match c {
        Data::DateTime(t) => t.as_f64(),
        Data::Float(f) => *f,
        Data::Int(0) => 0.,
        _ => return mins(&c.to_string()),
    };
    (0.0..=1.0)
        .contains(&v)
        .then_some((v * 1440.).round() as i32)
}
type Rows = Vec<(String, Lesson)>;
fn parse(bytes: Vec<u8>) -> Result<(Rows, Vec<String>)> {
    ensure!(bytes.len() <= 5_000_000, "Файл больше 5 МБ");
    let mut book =
        open_workbook_auto_from_rs(Cursor::new(bytes)).context("Не удалось открыть книгу")?;
    let mut out = vec![];
    let mut errors = vec![];
    for sheet in book.sheet_names() {
        let table = book.worksheet_range(&sheet)?;
        let mut rows = table.rows();
        let Some(head) = rows.next() else { continue };
        let col = |aliases: &str| {
            head.iter().position(|v| {
                aliases
                    .split('|')
                    .any(|a| v.to_string().trim().to_lowercase() == a)
            })
        };
        let daycol = col("день|день недели|day").context("Нужен День")?;
        let roomcol = col("кабинет|аудитория|room").context("Нужен Кабинет")?;
        let time = col("время|time");
        let (start, end) = (col("начало|start"), col("конец|окончание|end"));
        ensure!(
            time.is_some() || start.is_some() && end.is_some(),
            "Нужны Время или Начало и Конец"
        );
        let subject = col("предмет|дисциплина|subject");
        let teacher = col("преподаватель|teacher");
        for (i, row) in rows.enumerate() {
            if row.iter().all(|v| v.to_string().trim().is_empty()) {
                continue;
            }
            let get = |c: usize| row.get(c).unwrap_or(&Data::Empty);
            let txt = |c: usize| get(c).to_string().trim().to_string();
            let room = txt(roomcol);
            let interval = if let Some(t) = time {
                txt(t)
                    .replace(['–', '—'], "-")
                    .split_once('-')
                    .and_then(|(a, b)| mins(a).zip(mins(b)))
            } else {
                start
                    .and_then(|v| clock(get(v)))
                    .zip(end.and_then(|v| clock(get(v))))
            };
            let loc = format!("{sheet}, строка {}", i + 2);
            ensure!(out.len() + errors.len() < 10000, "Больше 10000 строк");
            let Some(d) = day(&txt(daycol)) else {
                errors.push(format!("{loc}, День — неверный день недели"));
                continue;
            };
            let Some((a, b)) = interval else {
                errors.push(format!("{loc}, Время — заполните ЧЧ:ММ-ЧЧ:ММ"));
                continue;
            };
            if a >= b {
                errors.push(format!("{loc}, Время — конец должен быть позже начала"));
                continue;
            }
            out.push((
                loc,
                Lesson {
                    room,
                    weekday: d as i64,
                    start_min: a as i64,
                    end_min: b as i64,
                    subject: subject.map(txt).unwrap_or_default(),
                    teacher: teacher.map(txt).unwrap_or_default(),
                    cohort: col("группа|group").map(txt).unwrap_or_default(),
                },
            ));
        }
    }
    ensure!(!out.is_empty() || !errors.is_empty(), "Пустая книга");
    Ok((out, errors))
}
#[derive(Serialize, Deserialize, ToSchema)]
pub struct Report {
    version: i64,
    pub accepted: usize,
    pub applied: bool,
    pub errors: Vec<String>,
    sha256: String,
}
#[derive(Deserialize)]
pub struct Mode {
    mode: String,
}
#[utoipa::path(post,path="/api/v1/schedule/import",params(("mode"=String,Query)),request_body(content=String,content_type="multipart/form-data"),responses((status=200,body=Report)))]
pub async fn import(
    State(a): State<App>,
    Extension(u): Extension<User>,
    axum::extract::Query(q): axum::extract::Query<Mode>,
    mut file: axum::extract::Multipart,
) -> Res<Json<Report>> {
    u.admin()?;
    if !matches!(q.mode.as_str(), "strict" | "partial" | "preview") {
        return Err(err("mode", "Режим strict, preview или partial"));
    }
    let fail = || err("file", "Пришлите файл Excel до 5 МБ");
    let data = file
        .next_field()
        .await
        .map_err(|_| fail())?
        .ok_or_else(fail)?
        .bytes()
        .await
        .map_err(|_| fail())?;
    ingest(&a, &u, &q.mode, data.to_vec()).await
}
pub async fn ingest(a: &App, u: &User, mode: &str, data: Vec<u8>) -> Res<Json<Report>> {
    use sha2::{Digest, Sha256};
    u.admin()?;
    let fail = || err("file", "Ошибка чтения Excel");
    let hash = format!("{:x}", Sha256::digest(&data));
    let (rows, errors) = tokio::task::spawn_blocking(move || parse(data))
        .await
        .map_err(|_| fail())?
        .map_err(|e| err("file", &e.to_string()))?;
    apply(a, u, mode, rows, errors, hash, None).await
}
pub async fn apply(
    a: &App,
    u: &User,
    mode: &str,
    rows: Rows,
    mut errors: Vec<String>,
    hash: String,
    expected: Option<i64>,
) -> Res<Json<Report>> {
    u.admin()?;
    let mut tx = write(a).await?;
    if let Some(v) = expected
        && sqlx::query_scalar::<_, i64>("SELECT version FROM guard")
            .fetch_one(&mut *tx)
            .await?
            != v
    {
        return Err(err("stale", "Расписание изменилось. Загрузите его снова."));
    }
    let names: Vec<String> = sqlx::query_scalar("SELECT name FROM room")
        .fetch_all(&mut *tx)
        .await?;
    let bookings: Vec<Booking> =
        sqlx::query_as("SELECT * FROM booking WHERE status='active' AND ends>$1")
            .bind(now())
            .fetch_all(&mut *tx)
            .await?;
    let mut good = Vec::new();
    for (loc, l) in rows {
        if !names.contains(&l.room) {
            errors.push(format!("{loc}, Кабинет — неизвестный {}", l.room))
        } else if good.iter().any(|o: &Lesson| {
            o.room == l.room
                && o.weekday == l.weekday
                && o.start_min < l.end_min
                && o.end_min > l.start_min
        }) {
            errors.push(format!("{loc}, Время — пересечение занятий {}", l.room))
        } else if bookings.iter().any(|b| {
            super::booking::overlaps(a, std::slice::from_ref(&l), &b.room, b.starts, b.ends)
        }) {
            errors.push(format!("{loc}, Время — активная бронь {}", l.room))
        } else {
            good.push(l)
        }
    }
    let applied = !good.is_empty() && mode != "preview" && (mode == "partial" || errors.is_empty());
    let version: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(version),0)+1 FROM schedule_entry")
        .fetch_one(&mut *tx)
        .await?;
    if applied {
        for l in &good {
            sqlx::query("INSERT INTO schedule_entry VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
                .bind(version)
                .bind(&l.room)
                .bind(l.weekday)
                .bind(l.start_min)
                .bind(l.end_min)
                .bind(&l.subject)
                .bind(&l.teacher)
                .bind(&l.cohort)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("UPDATE guard SET version=$1")
            .bind(version)
            .execute(&mut *tx)
            .await?;
        emit(
            &mut tx,
            "schedule_imported",
            "",
            u.id,
            version,
            &good.len().to_string(),
            0.,
        )
        .await?;
    }
    let report = Report {
        version,
        accepted: good.len(),
        applied,
        errors,
        sha256: hash,
    };
    sqlx::query("INSERT INTO reports SELECT COALESCE(MAX(id),0)+1,$1 FROM reports")
        .bind(serde_json::to_string(&report).unwrap())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(report))
}
#[utoipa::path(get,path="/api/v1/schedule/report",responses((status=200,body=Report)))]
pub async fn report(State(a): State<App>, Extension(u): Extension<User>) -> Res<Json<Report>> {
    u.admin()?;
    let text: String = sqlx::query_scalar("SELECT report FROM reports ORDER BY id DESC LIMIT 1")
        .fetch_optional(&a.db)
        .await?
        .ok_or_else(|| err("missing", "Нет отчёта"))?;
    Ok(Json(
        serde_json::from_str(&text).map_err(|_| err("report", "Ошибка отчёта"))?,
    ))
}
#[utoipa::path(post,path="/api/v1/schedule/rollback",responses((status=200,body=i64)))]
pub async fn rollback(State(a): State<App>, Extension(u): Extension<User>) -> Res<Json<i64>> {
    u.admin()?;
    let mut tx = write(&a).await?;
    let v: i64 = sqlx::query_scalar("SELECT version FROM guard")
        .fetch_one(&mut *tx)
        .await?;
    if v < 1 {
        return Err(err("version", "Нет предыдущей версии"));
    }
    sqlx::query("UPDATE guard SET version=version-1")
        .execute(&mut *tx)
        .await?;
    let ls = sqlx::query_as(super::LESSONS).fetch_all(&mut *tx).await?;
    for b in sqlx::query_as::<_, Booking>("SELECT * FROM booking WHERE status='active' AND ends>$1")
        .bind(now())
        .fetch_all(&mut *tx)
        .await?
    {
        if super::booking::overlaps(&a, &ls, &b.room, b.starts, b.ends) {
            return Err(err("slot_conflict", "Откат пересекается с бронью"));
        }
    }
    emit(
        &mut tx,
        "schedule_imported",
        "",
        u.id,
        v - 1,
        "rollback",
        0.,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(v - 1))
}
#[test]
fn books() {
    assert_eq!(
        parse(include_bytes!("../../samples/schedule_sample.xlsx").to_vec())
            .unwrap()
            .0
            .len(),
        150
    );
    assert_eq!(
        parse(include_bytes!("../../samples/schedule_broken.xlsx").to_vec())
            .unwrap()
            .1
            .len(),
        3
    );
}
