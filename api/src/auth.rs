//! การล็อกอิน: session token ในคุกกี้ ot_session หรือ Authorization: Bearer
use axum::{async_trait, extract::FromRequestParts, http::{header, request::Parts, HeaderMap, StatusCode}};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::Serialize;
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::{error::{AppError, AppResult}, state::{now_ms, AppState}};

pub const SESSION_TTL_MS: i64 = 30 * 86_400_000;
const PASSWORD_ROUNDS: u32 = 180_000;
type HmacSha256 = Hmac<Sha256>;

/// พนักงานที่ล็อกอินอยู่
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Actor {
    pub id: i64,
    pub emp_code: String,
    pub role: String,
    pub first_th: Option<String>,
    pub last_th: Option<String>,
    pub nickname: Option<String>,
    pub department: Option<String>,
    pub branch: Option<String>,
    pub is_demo: bool,
    pub login_username: Option<String>,
    pub must_change_password: bool,
}

fn role_rank(role: &str) -> u8 {
    match role {
        "employee" => 1,
        "supervisor" => 2,
        "executive" | "hr" | "admin" => 4,
        _ => 0,
    }
}
impl Actor {
    pub fn has_role(&self, role: &str) -> bool {
        role_rank(&self.role) >= role_rank(role)
    }
    pub fn need(&self, role: &str) -> AppResult<()> {
        if self.has_role(role) { Ok(()) } else { Err(AppError::forbidden("ไม่มีสิทธิ์")) }
    }
}

/// token จากคุกกี้ ot_session หรือ Bearer (ตัวอักษร base64url เท่านั้น)
pub fn token_from(headers: &HeaderMap) -> Option<String> {
    let ok = |t: &str| !t.is_empty() && t.len() <= 128 && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let cookie = headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|kv| kv.trim().strip_prefix("ot_session=").map(str::to_string));
    let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::to_string);
    cookie.or(bearer).filter(|t| ok(t))
}

#[async_trait]
impl FromRequestParts<AppState> for Actor {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, Self::Rejection> {
        let token = token_from(&parts.headers).ok_or_else(AppError::unauthorized)?;
        let actor = sqlx::query_as::<_, Actor>(
            "SELECT e.id, e.emp_code, e.role, e.first_th, e.last_th, e.nickname, e.department, e.branch, e.is_demo, e.login_username, e.must_change_password
             FROM sessions s JOIN employees e ON e.id = s.employee_id
             WHERE s.token = $1 AND s.expires_at > $2 AND e.active",
        )
        .bind(token).bind(now_ms())
        .fetch_optional(&st.db).await?
        .ok_or_else(AppError::unauthorized)
        ?;
        if actor.must_change_password && !["/api/me", "/api/my/credentials"].contains(&parts.uri.path()) {
            return Err(AppError::forbidden("กรุณาเปลี่ยนรหัสผ่านเริ่มต้นก่อนเข้าใช้งาน"));
        }
        Ok(actor)
    }
}

fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> Vec<u8> {
    let mut block = salt.to_vec();
    block.extend_from_slice(&1u32.to_be_bytes());
    let mut mac = HmacSha256::new_from_slice(password).expect("HMAC accepts any key length");
    mac.update(&block);
    let mut u = mac.finalize().into_bytes().to_vec();
    let mut result = u.clone();
    for _ in 1..rounds {
        let mut mac = HmacSha256::new_from_slice(password).expect("HMAC accepts any key length");
        mac.update(&u);
        u = mac.finalize().into_bytes().to_vec();
        for (out, byte) in result.iter_mut().zip(&u) { *out ^= byte; }
    }
    result
}

pub fn make_password_hash(password: &str) -> String {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    let digest = pbkdf2_sha256(password.as_bytes(), &salt, PASSWORD_ROUNDS);
    format!("pbkdf2-sha256${}${}${}", PASSWORD_ROUNDS, hex::encode(salt), hex::encode(digest))
}

pub fn verify_password(password: &str, encoded: Option<&str>) -> bool {
    let Some(encoded) = encoded else {
        let _ = pbkdf2_sha256(password.as_bytes(), &[0u8; 16], PASSWORD_ROUNDS);
        return false;
    };
    let parts: Vec<&str> = encoded.split('$').collect();
    if parts.len() != 4 || parts[0] != "pbkdf2-sha256" { return false; }
    let Ok(rounds) = parts[1].parse::<u32>() else { return false; };
    let (Ok(salt), Ok(expected)) = (hex::decode(parts[2]), hex::decode(parts[3])) else { return false; };
    if !(100_000..=500_000).contains(&rounds) || salt.len() < 16 || expected.len() != 32 { return false; }
    let actual = pbkdf2_sha256(password.as_bytes(), &salt, rounds);
    bool::from(actual.as_slice().ct_eq(expected.as_slice()))
}

pub async fn password_hash_async(password: String) -> AppResult<String> {
    tokio::task::spawn_blocking(move || make_password_hash(&password)).await
        .map_err(|_| AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "สร้างรหัสผ่านไม่สำเร็จ"))
}

pub async fn password_matches_async(password: String, encoded: Option<String>) -> AppResult<bool> {
    tokio::task::spawn_blocking(move || verify_password(&password, encoded.as_deref())).await
        .map_err(|_| AppError::new(StatusCode::INTERNAL_SERVER_ERROR, "ตรวจรหัสผ่านไม่สำเร็จ"))
}

pub fn valid_login_username(username: &str) -> bool {
    (3..=40).contains(&username.len()) && username.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub async fn new_session(st: &AppState, employee_id: i64, via: &str) -> AppResult<String> {
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    let token = URL_SAFE_NO_PAD.encode(b);
    let t = now_ms();
    sqlx::query("INSERT INTO sessions(token, employee_id, created_at, expires_at, via) VALUES ($1, $2, $3, $4, $5)")
        .bind(&token).bind(employee_id).bind(t).bind(t + SESSION_TTL_MS).bind(via)
        .execute(&st.db).await?;
    Ok(token)
}

/// โรงงานที่หัวหน้ารับผิดชอบ (ผู้ดูแลระบบ = ทุกโรงงาน)
pub async fn supervisor_factories(st: &AppState, actor: &Actor) -> AppResult<Vec<i64>> {
    let rows = if actor.role == "admin" {
        sqlx::query_scalar::<_, i64>("SELECT id FROM factories ORDER BY id").fetch_all(&st.db).await?
    } else {
        sqlx::query_scalar::<_, i64>("SELECT factory_id FROM supervisor_factories WHERE employee_id = $1 ORDER BY factory_id").bind(actor.id).fetch_all(&st.db).await?
    };
    Ok(rows)
}

/// แผนกที่หัวหน้ารับผิดชอบ (HR/ผู้ดูแลระบบ = ทุกแผนก)
pub async fn supervisor_departments(st: &AppState, actor: &Actor) -> AppResult<Vec<String>> {
    let rows = if actor.role == "hr" || actor.role == "admin" {
        sqlx::query_scalar::<_, String>("SELECT DISTINCT department FROM employees WHERE active AND department IS NOT NULL AND btrim(department) <> '' ORDER BY department")
            .fetch_all(&st.db).await?
    } else {
        sqlx::query_scalar::<_, String>("SELECT department FROM supervisor_departments WHERE employee_id = $1 ORDER BY department")
            .bind(actor.id).fetch_all(&st.db).await?
    };
    Ok(rows)
}

/// คำขอมาจากเครื่องนี้เองหรือไม่ — ผ่านอุโมงค์/พร็อกซีภายนอก (ngrok ฯลฯ) จะมี X-Forwarded-* ที่ไม่ใช่ localhost
pub fn is_local_request(headers: &HeaderMap) -> bool {
    let local_ip = |s: &str| { let s = s.trim().trim_start_matches("::ffff:"); s == "127.0.0.1" || s == "::1" || s == "localhost" };
    let fwd_for = headers.get("x-forwarded-for").map(|v| v.to_str().unwrap_or("?")).map(|v| v.split(',').all(local_ip)).unwrap_or(true);
    let fwd_host = headers.get("x-forwarded-host").map(|v| v.to_str().unwrap_or("?"))
        .map(|h| { let name = h.trim().rsplit_once(':').map_or(h.trim(), |(n, p)| if p.bytes().all(|b| b.is_ascii_digit()) { n } else { h.trim() }); local_ip(name) || name == "[::1]" })
        .unwrap_or(true);
    fwd_for && fwd_host
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn h(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs { m.insert(*k, HeaderValue::from_static(v)); }
        m
    }

    #[test]
    fn token_from_cookie_or_bearer() {
        assert_eq!(token_from(&h(&[("cookie", "a=1; ot_session=abc-_9; b=2")])).as_deref(), Some("abc-_9"));
        assert_eq!(token_from(&h(&[("authorization", "Bearer tok123")])).as_deref(), Some("tok123"));
        assert_eq!(token_from(&h(&[("authorization", "Bearer bad token!")])), None);
        assert_eq!(token_from(&h(&[])), None);
    }

    #[test]
    fn demo_login_only_from_this_machine() {
        assert!(is_local_request(&h(&[])));
        assert!(is_local_request(&h(&[("x-forwarded-for", "::1"), ("x-forwarded-host", "localhost:3100")]))); // ผ่าน Next.js ในเครื่อง
        assert!(!is_local_request(&h(&[("x-forwarded-for", "203.0.113.9")])));
        assert!(!is_local_request(&h(&[("x-forwarded-for", "203.0.113.9, ::1"), ("x-forwarded-host", "x.ngrok-free.dev")])));
        assert!(!is_local_request(&h(&[("x-forwarded-host", "x.ngrok-free.dev")])));
    }
}
