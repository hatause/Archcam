mod excel;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use teloxide::{
    net::Download,
    prelude::*,
    types::{KeyboardButton, KeyboardMarkup},
};
use tokio::sync::Mutex;
#[derive(Clone)]
struct Client {
    http: reqwest::Client,
    url: String,
    key: String,
    admin: u64,
    pending: Arc<Mutex<Option<(Instant, Vec<Value>)>>>,
}
impl Client {
    async fn call(
        &self,
        id: u64,
        method: reqwest::Method,
        path: &str,
        body: Value,
    ) -> Result<Value> {
        let resp = self
            .http
            .request(method, format!("{}{path}", self.url))
            .bearer_auth(&self.key)
            .header("x-user", id)
            .json(&body)
            .send()
            .await
            .context("Нет связи с API")?;
        ensure!(resp.status().is_success(), "{}", resp.text().await?);
        Ok(resp.json().await?)
    }
    async fn handle(&self, bot: &Bot, msg: &Message) -> Result<String> {
        use reqwest::Method;
        ensure!(msg.chat.is_private(), "Откройте личный чат с ботом");
        let user = msg.from.as_ref().context("Нет ID")?.id.0;
        if let Some(doc) = msg.document() {
            ensure!(user == self.admin, "Импорт доступен только администратору");
            *self.pending.lock().await = None;
            let name = doc.file_name.clone().unwrap_or_default().to_lowercase();
            ensure!(
                (name.ends_with(".xls") || name.ends_with(".xlsx")) && doc.file.size <= 5_000_000,
                "Нужен XLS или XLSX до 5 МБ"
            );
            let f = bot
                .get_file(doc.file.id.clone())
                .await
                .map_err(|_| anyhow::anyhow!("Ошибка Telegram"))?;
            let mut buf = vec![];
            bot.download_file(&f.path, &mut buf)
                .await
                .map_err(|_| anyhow::anyhow!("Не удалось получить файл"))?;
            let rows = tokio::task::spawn_blocking(move || excel::parse(buf)).await??;
            self.call(
                user,
                Method::POST,
                "/schedule",
                json!({"preview":true,"entries":rows}),
            )
            .await?;
            let n = rows.len();
            *self.pending.lock().await = Some((Instant::now(), rows));
            return Ok(format!(
                "Проверено {n} строк. Ошибок нет. /apply заменит всё недельное расписание в течение 5 минут. /discard отменит импорт."
            ));
        }
        let mut args = msg.text().unwrap_or("").split_whitespace();
        match args.next().unwrap_or(""){
 "/apply"|"/discard" if user==self.admin=>{
 let (time,rows)=self.pending.lock().await.take().context("Нет файла для импорта")?;
 if msg.text()!=Some("/apply"){return Ok("Импорт отменён".into())}
 ensure!(time.elapsed()<Duration::from_secs(300),"Загрузите файл повторно");
 self.call(user,Method::POST,"/schedule",json!({"entries":rows})).await?;
 Ok(format!("Расписание обновлено. Строк {}",rows.len()))}
 "/free"|"/find"|"/mine"=>{
 let mine=msg.text()==Some("/mine");
 let m=args.next().unwrap_or("80").parse::<u32>().ok().filter(|n|(1..=180).contains(n)).context("Укажите 1–180 минут")?;
 let campus=args.next().unwrap_or("").to_lowercase();
 let floor=args.next().unwrap_or("");
 let data=self.call(user,Method::GET,&format!("/rooms?minutes={m}"),Value::Null).await?;
 let mut lines=vec![];
 for row in data.as_array().context("Формат API")?{
 let name=row["name"].as_str().unwrap_or("");
 if mine{if let Some(id)=row["mine"].as_i64(){lines.push(format!("{name} до {} · После отмены пауза 5 минут. /cancelbook {id}",row["booking"].as_str().unwrap_or("")))}}
 else if row["free"]==true && row["campus"].as_str().unwrap_or("").to_lowercase().starts_with(&campus)&&name.trim_start_matches(|c:char|!c.is_ascii_digit()).starts_with(floor){
 lines.push(format!("{name} · /book {m} {name}"))}
 }
 if mine && let Some(n)=data[0]["wait_seconds"].as_i64().filter(|n|*n>0){lines.push(format!("До новой брони {} мин {} сек.",n/60,n%60));}
 if lines.is_empty(){return Ok(if mine{"Нет активных броней"}else{"Нет подходящих кабинетов"}.into())}
 Ok(lines.join("\n"))}
 "/book"=>{
 let m=args.next().and_then(|s|s.parse::<i32>().ok()).context("/book 80 A-101")?;
 let name=args.collect::<Vec<_>>().join(" ");
 let row=self.call(user,Method::POST,"/bookings",json!({"room":name,"minutes":m})).await.map_err(|e|if e.to_string().contains("активная бронь"){anyhow::anyhow!("{e} Посмотреть бронь — /mine")}else{e})?;
 Ok(format!("{name} забронирован на {m} мин. После отмены пауза 5 минут. /cancelbook {}",row["id"]))}
 "/cancelbook"|"/cancel"|"Отменить"=>{
 let id=args.next().and_then(|s|s.trim_start_matches('№').parse::<i64>().ok()).context("Укажите номер брони из /mine")?;
 self.call(user,Method::DELETE,&format!("/bookings/{id}"),Value::Null).await?;
 Ok("Бронь отменена. Следующая бронь доступна через 5 минут.".into())}
 _=>Ok("Айтутор · Алматы\nОдна активная бронь. После отмены действует пауза 5 минут. Если аудитория остаётся пустой 12 минут по данным камеры, бронь снимается.\n/free 80 — свободны следующие 80 минут\n/find 30 A 2 — корпус A, этаж 2\n/book 80 A-201 — занять сейчас\n/mine — мои брони\n/cancelbook 12 — отменить бронь №12\nАдминистратору — отправьте расписание XLSX или XLS.".into())
 }
    }
}
#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    if let Some(path) = std::env::args().nth(1) {
        println!(
            "{}",
            serde_json::to_string_pretty(&excel::parse(std::fs::read(path)?)?)?
        );
        return Ok(());
    }
    let c = Client {
        key: std::env::var("BOT_KEY")?,
        url: std::env::var("API_URL").unwrap_or_else(|_| "http://127.0.0.1:8088".into()),
        admin: std::env::var("SUPERUSER_ID")?.trim().parse()?,
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(45))
            .build()?,
        pending: Default::default(),
    };
    let token = std::env::var("TELOXIDE_TOKEN")?;
    ensure!(!token.is_empty() && c.admin > 0, "Укажите токен и ID");
    teloxide::repl(Bot::new(token), move |bot: Bot, msg: Message| {
        let c = c.clone();
        async move {
            let text = c.handle(&bot, &msg).await.unwrap_or_else(|e| e.to_string());
            let mut keys = KeyboardMarkup::new([[
                KeyboardButton::new("/free 80"),
                KeyboardButton::new("/free 30"),
                KeyboardButton::new("/mine"),
            ]])
            .resize_keyboard();
            if msg.chat.is_private()
                && let Some((_, number)) = text.rsplit_once("/cancelbook ")
                && let Ok(id) = number.parse::<i64>()
            {
                keys = keys.append_row([KeyboardButton::new(format!("Отменить №{id}"))]);
            }
            let chars: Vec<char> = text.chars().collect();
            for chunk in chars.chunks(1800) {
                bot.send_message(msg.chat.id, chunk.iter().collect::<String>())
                    .reply_markup(keys.clone())
                    .await?;
            }
            respond(())
        }
    })
    .await;
    Ok(())
}
