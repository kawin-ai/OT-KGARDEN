//! สถานะร่วมของแอป: ฐานข้อมูล, ค่าตั้งค่า, HTTP client สำหรับเรียก LINE, โฟลเดอร์เก็บรูป
use std::{env, path::PathBuf, sync::Arc, time::{SystemTime, UNIX_EPOCH}};

use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub cfg: Arc<Config>,
    pub http: reqwest::Client,
    pub data_dir: PathBuf,
}

/// ค่าตั้งค่าจาก environment (ชื่อเดียวกับ .env ของระบบเดิม)
#[derive(Clone, Default)]
pub struct Config {
    pub channel_secret: String,
    pub channel_access_token: String,
    pub login_channel_id: String,
    pub liff_id: String,
    pub base_url: String,
    pub dev: bool,
}
impl Config {
    pub fn from_env() -> Self {
        let v = |k: &str| env::var(k).unwrap_or_default();
        Config {
            channel_secret: v("LINE_CHANNEL_SECRET"),
            channel_access_token: v("LINE_CHANNEL_ACCESS_TOKEN"),
            login_channel_id: v("LINE_LOGIN_CHANNEL_ID"),
            liff_id: v("LIFF_ID"),
            base_url: Some(v("OT_BASE_URL")).filter(|s| !s.is_empty()).unwrap_or_else(|| "http://localhost:3100".into()),
            dev: v("OT_DEV") == "1",
        }
    }
}

/// เวลาปัจจุบันเป็น epoch milliseconds
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub async fn get_setting(db: &PgPool, key: &str) -> Result<Option<String>, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, Option<String>>("SELECT value FROM settings WHERE key = $1").bind(key).fetch_optional(db).await?.flatten())
}

pub async fn audit(conn: &mut sqlx::PgConnection, actor_id: Option<i64>, action: &str, target: &str, detail: serde_json::Value) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO audit_log(actor_id, action, target, detail, created_at) VALUES ($1, $2, $3, $4, $5)")
        .bind(actor_id).bind(action).bind(target).bind(detail.to_string()).bind(now_ms())
        .execute(conn).await?;
    Ok(())
}
