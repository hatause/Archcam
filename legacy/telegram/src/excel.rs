use anyhow::{Context, Result, ensure};
use calamine::{Data, Reader, open_workbook_auto_from_rs};
use serde_json::{Value, json};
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
pub fn parse(bytes: Vec<u8>) -> Result<Vec<Value>> {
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
            if let Some((d, (a, b))) = day(&txt(daycol))
                .zip(interval)
                .filter(|(_, (a, b))| a < b && !room.is_empty() && room.chars().count() <= 64)
            {
                out.push(json!({"room":room,"weekday":d,"start_min":a,"end_min":b,"subject":subject.map(txt).filter(|x|!x.is_empty()).unwrap_or_else(||"Занятие".into()),"teacher":teacher.map(txt).unwrap_or_default()}));
            } else {
                errors.push(format!(
                    "{} · строка {} · проверь день, время и кабинет",
                    sheet,
                    i + 2
                ))
            }
            ensure!(out.len() + errors.len() <= 10000, "Больше 10000 строк");
        }
    }
    ensure!(
        errors.is_empty(),
        "Ошибок {}\n{}",
        errors.len(),
        errors
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    ensure!(!out.is_empty(), "Расписание пусто");
    Ok(out)
}
#[test]
fn boundaries() {
    assert_eq!(mins("24:00"), Some(1440));
    assert_eq!(mins("9:76"), None);
    assert_eq!(day("ВТ"), Some(2));
    assert_eq!(clock(&Data::Float(0.5)), Some(720));
}

#[test]
fn binary_and_xml_excel_match() {
    let x = parse(include_bytes!("../example.xlsx").to_vec()).unwrap();
    let b = parse(include_bytes!("../example.xls").to_vec()).unwrap();
    assert_eq!(x, b);
    assert_eq!(x.len(), 3);
    assert!(parse(b"invalid".to_vec()).is_err());
}
