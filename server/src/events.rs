use super::*;
use axum::extract::{Query, WebSocketUpgrade, ws::Message};
#[derive(Serialize, ToSchema, FromRow)]
pub struct Event {
    pub id: i64,
    kind: String,
    room: String,
    recipient: i64,
    booking: i64,
    at_time: i64,
    state: String,
    confidence: f64,
}
pub async fn write(a: &Core) -> Res<Tx> {
    let mut tx = a.db.begin().await?;
    sqlx::query("UPDATE guard SET version=version WHERE id=1")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}
pub async fn emit(
    tx: &mut Tx,
    kind: &str,
    room: &str,
    recipient: i64,
    booking: i64,
    state: &str,
    confidence: f64,
) -> Res<()> {
    sqlx::query("INSERT INTO events SELECT COALESCE(MAX(id),0)+1,$1,$2,$3,$4,$5,$6,$7 FROM events")
        .bind(kind)
        .bind(room)
        .bind(recipient)
        .bind(booking)
        .bind(now())
        .bind(state)
        .bind(confidence)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
#[derive(Deserialize)]
pub struct Cursor {
    since: Option<i64>,
}
#[utoipa::path(get,path="/ws/events",responses((status=101,body=Event)))]
pub async fn stream(
    State(a): State<App>,
    Extension(u): Extension<User>,
    Query(c): Query<Cursor>,
    ws: WebSocketUpgrade,
) -> Res<Response> {
    u.admin()?;
    let mut id = match c.since {
        Some(id) => id,
        None => {
            sqlx::query_scalar("SELECT COALESCE(MAX(id),0) FROM events")
                .fetch_one(&a.db)
                .await?
        }
    };
    Ok(ws.on_upgrade(move|mut socket|async move{
loop{tokio::select!{m=socket.recv()=>{match m{Some(Ok(Message::Close(_)))|None|Some(Err(_))=>return,_=>continue}},_=tokio::time::sleep(std::time::Duration::from_millis(400))=>{}} 
let Ok(batch)=sqlx::query_as::<_,Event>("SELECT * FROM events WHERE id>$1 ORDER BY id LIMIT 100").bind(id).fetch_all(&a.db).await else{return};
for e in batch{id=e.id;if socket.send(Message::Text(json!(e).to_string().into())).await.is_err(){return}}
}}))
}
