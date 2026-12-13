use serde::{Deserialize, Serialize};
#[derive(Serialize, Deserialize, Debug, Clone, sqlx::FromRow)]
pub struct Room {
    pub name: String,
    pub campus: String,
    pub threshold: f32,
    pub camera: Option<i16>,
    pub stale: bool,
    pub fault: Option<String>,
    pub wait_seconds: i32,
    pub active_id: Option<i64>,
    pub arrived: Option<bool>,
    pub started: Option<String>,
    pub confidence: Option<f32>,
    pub lesson: Option<String>,
    pub next_lesson: Option<String>,
    pub booking: Option<String>,
    pub mine: Option<i64>,
    pub free: bool,
    pub until_time: Option<String>,
}
#[derive(Serialize, Deserialize, Debug, Clone, sqlx::FromRow, Default)]
pub struct Lesson {
    pub room: String,
    pub weekday: i32,
    pub start_min: i32,
    pub end_min: i32,
    pub subject: String,
    #[serde(default)]
    pub teacher: String,
}
pub fn env(k: &str) -> String {
    std::env::var(k)
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| panic!("Missing {k}"))
}
pub fn api() -> String {
    std::env::var("API_URL").unwrap_or_else(|_| "http://127.0.0.1:8088".into())
}
