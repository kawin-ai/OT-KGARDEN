//! การเชื่อมต่อ LINE: ตรวจลายเซ็น webhook, กัน event ซ้ำ, ส่งข้อความ, ดึงรูป, โปรไฟล์, rich menu, ตรวจ LIFF id token
//! ทำงานได้ 2 โหมด: มี token จริง → เรียก LINE; ไม่มี → เก็บลง line_outbox อย่างเดียว
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::{error::{AppError, AppResult}, i18n::{fmt_time, tr}, state::{now_ms, AppState}};

const API: &str = "https://api.line.me";
const API_DATA: &str = "https://api-data.line.me";

/// ตรวจ X-Line-Signature = base64(HMAC-SHA256(channelSecret, body))
pub fn verify_signature(raw: &[u8], signature: Option<&str>, secret: &str) -> bool {
    let Some(sig) = signature.and_then(|s| STANDARD.decode(s).ok()) else { return false };
    if secret.is_empty() {
        return false;
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else { return false };
    mac.update(raw);
    mac.finalize().into_bytes().ct_eq(&sig).into()
}

/// กัน event ซ้ำด้วย webhookEventId (LINE อาจส่งซ้ำเมื่อ retry) — คืน true ถ้าเคยรับแล้ว
pub async fn seen_event(st: &AppState, ev: &Value) -> AppResult<bool> {
    let s = &ev["source"];
    let who = ["userId", "groupId", "roomId"].iter().find_map(|k| s[*k].as_str()).unwrap_or("");
    let typ = ev["type"].as_str().unwrap_or("");
    let id = ev["webhookEventId"].as_str().map(str::to_string).unwrap_or_else(|| format!("{typ}:{}:{who}", ev["timestamp"]));
    let r = sqlx::query("INSERT INTO line_events(webhook_event_id, event_type, received_at) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(id).bind(typ).bind(now_ms())
        .execute(&st.db).await?;
    Ok(r.rows_affected() == 0)
}

pub enum Target<'a> {
    Reply(&'a str),
    Push(&'a str),
}

/// ส่งข้อความตอบกลับ (reply ฟรี) หรือ push (นับโควตา) — บันทึกลง outbox ทุกครั้ง; ไม่มี token = เก็บไว้เฉย ๆ
pub async fn send(st: &AppState, target: Target<'_>, messages: Vec<Value>) -> AppResult<()> {
    let (payload, to, reply_token, path) = match target {
        Target::Reply(t) => (json!({ "replyToken": t, "messages": messages }), None, Some(t), "/v2/bot/message/reply"),
        Target::Push(u) => (json!({ "to": u, "messages": messages }), Some(u), None, "/v2/bot/message/push"),
    };
    let id: i64 = sqlx::query_scalar("INSERT INTO line_outbox(line_user_id, reply_token, payload, created_at) VALUES ($1, $2, $3, $4) RETURNING id")
        .bind(to).bind(reply_token).bind(payload.to_string()).bind(now_ms())
        .fetch_one(&st.db).await?;
    let token = &st.cfg.channel_access_token;
    if token.is_empty() {
        return Ok(());
    }
    let err = match st.http.post(format!("{API}{path}")).bearer_auth(token).json(&payload).send().await {
        Ok(r) if r.status().is_success() => None,
        Ok(r) => Some(format!("{} {}", r.status().as_u16(), r.text().await.unwrap_or_default())),
        Err(e) => Some(e.to_string()),
    };
    match err {
        None => sqlx::query("UPDATE line_outbox SET sent = TRUE WHERE id = $1").bind(id).execute(&st.db).await?,
        Some(e) => sqlx::query("UPDATE line_outbox SET error = $1 WHERE id = $2").bind(e).bind(id).execute(&st.db).await?,
    };
    Ok(())
}

/// ดึงไฟล์รูปจากข้อความ LINE มาเก็บในระบบ → (ไบต์, mime)
pub async fn fetch_message_content(st: &AppState, message_id: &str) -> Result<(Vec<u8>, String), String> {
    let token = &st.cfg.channel_access_token;
    if token.is_empty() {
        return Err("ยังไม่ได้ตั้ง LINE_CHANNEL_ACCESS_TOKEN".into());
    }
    let r = st.http.get(format!("{API_DATA}/v2/bot/message/{message_id}/content")).bearer_auth(token).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("ดึงรูปจาก LINE ไม่สำเร็จ: {}", r.status().as_u16()));
    }
    let mime = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("image/jpeg").to_string();
    Ok((r.bytes().await.map_err(|e| e.to_string())?.to_vec(), mime))
}

async fn get_json(st: &AppState, path: &str) -> Option<Value> {
    let token = &st.cfg.channel_access_token;
    if token.is_empty() {
        return None;
    }
    let r = st.http.get(format!("{API}{path}")).bearer_auth(token).send().await.ok()?;
    if r.status().is_success() { r.json().await.ok() } else { None }
}

/// ชื่อกลุ่ม LINE — ไม่มี token หรือเรียกไม่สำเร็จ คืน None (ห้องแชทหลายคนไม่มีชื่อ)
pub async fn group_name(st: &AppState, group_id: &str) -> Option<String> {
    get_json(st, &format!("/v2/bot/group/{group_id}/summary")).await?["groupName"].as_str().map(str::to_string)
}

/// ภาษาของแอป LINE ของผู้ใช้ (จากโปรไฟล์)
pub async fn profile_language(st: &AppState, user_id: &str) -> Option<String> {
    get_json(st, &format!("/v2/bot/profile/{user_id}")).await?["language"].as_str().map(str::to_string)
}

/// ผูก rich menu ให้ผู้ใช้คนเดียว — ไม่นับโควตาข้อความ
pub async fn link_rich_menu(st: &AppState, user_id: &str, rich_menu_id: &str) -> bool {
    let token = &st.cfg.channel_access_token;
    if token.is_empty() || user_id.is_empty() || rich_menu_id.is_empty() {
        return false;
    }
    matches!(st.http.post(format!("{API}/v2/bot/user/{user_id}/richmenu/{rich_menu_id}")).bearer_auth(token).send().await, Ok(r) if r.status().is_success())
}

pub struct LineIdentity {
    pub sub: String,
    pub picture: Option<String>,
    pub name: String,
}

/// ตรวจ LIFF ID token กับ LINE → ตัวตนผู้ใช้ (ห้ามเชื่อ userId ที่หน้าเว็บส่งมาเอง)
pub async fn verify_id_token(st: &AppState, id_token: &str) -> AppResult<LineIdentity> {
    if st.cfg.login_channel_id.is_empty() {
        return Err(AppError::bad("ยังไม่ได้ตั้ง LINE_LOGIN_CHANNEL_ID"));
    }
    let bad = || AppError::new(axum::http::StatusCode::UNAUTHORIZED, "id token ไม่ถูกต้อง");
    let r = st.http.post(format!("{API}/oauth2/v2.1/verify"))
        .form(&[("id_token", id_token), ("client_id", st.cfg.login_channel_id.as_str())])
        .send().await.map_err(|_| bad())?;
    if !r.status().is_success() {
        return Err(bad());
    }
    let j: Value = r.json().await.map_err(|_| bad())?;
    let sub = j["sub"].as_str().filter(|s| !s.is_empty()).ok_or_else(bad)?.to_string();
    Ok(LineIdentity { sub, picture: j["picture"].as_str().filter(|url| url.starts_with("https://")).map(str::to_owned), name: j["name"].as_str().unwrap_or("").to_string() })
}

// --- ข้อความ ---
pub fn liff_url(st: &AppState, path: &str) -> String {
    if st.cfg.liff_id.is_empty() { format!("{}/liff/{path}", st.cfg.base_url) } else { format!("https://liff.line.me/{}{path}", st.cfg.liff_id) }
}
pub fn text(t: impl Into<String>) -> Value {
    json!({ "type": "text", "text": t.into() })
}
/// ปุ่มเมนู 4 ปุ่มตามภาษา · pin_lang ใส่ภาษาในลิงก์ — ในกลุ่มไม่ใส่ ให้หน้า LIFF ใช้ภาษาของคนที่กดเอง
pub fn menu_message(st: &AppState, lang: &str, pin_lang: bool) -> Value {
    let action = |p: &str, key: &str| {
        let q = if pin_lang { format!("?p={p}&lang={lang}") } else { format!("?p={p}") };
        json!({ "type": "uri", "label": tr(lang, key, &[]), "uri": liff_url(st, &q) })
    };
    json!({ "type": "template", "altText": tr(lang, "menuAlt", &[]), "template": {
        "type": "buttons", "title": tr(lang, "menuTitle", &[]), "text": tr(lang, "menuText", &[]),
        "actions": [action("start", "btnStart"), action("progress", "btnProgress"), action("finish", "btnFinish"), action("mine", "btnMine")],
    } })
}
/// ข้อความสรุปหลังส่งตรวจ — entry คือ JSON จาก ot::get_entry
pub fn summary_message(entry: &Value, lang: &str, break_min: i64, hours: &str) -> Value {
    let s = |k: &str| entry[k].as_str().unwrap_or("").to_string();
    text(tr(lang, "summary", &[
        ("no", &s("entry_no")), ("seq", &entry["job_seq"].to_string()), ("job", &s("job_name")), ("factory", &s("factory_name")),
        ("start", &fmt_time(lang, entry["started_at"].as_i64())), ("end", &fmt_time(lang, entry["ended_at"].as_i64())),
        ("brk", &break_min.to_string()), ("h", hours),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_signature() {
        let body = br#"{"events":[]}"#;
        let mut mac = Hmac::<Sha256>::new_from_slice(b"testsecret").unwrap();
        mac.update(body);
        let sig = STANDARD.encode(mac.finalize().into_bytes());
        assert!(verify_signature(body, Some(&sig), "testsecret"));
        assert!(!verify_signature(body, Some(&sig), "other"));
        assert!(!verify_signature(b"{}", Some(&sig), "testsecret"));
        assert!(!verify_signature(body, Some("AAAA"), "testsecret"));
        assert!(!verify_signature(body, None, "testsecret"));
        assert!(!verify_signature(body, Some(&sig), "")); // ไม่ตั้ง secret = ไม่รับ webhook
    }
}

/// Read the profile from LINE itself and match it to the verified ID token.
pub async fn login_picture(st: &AppState, who: &LineIdentity, access_token: Option<&str>) -> Option<String> {
    if let Some(url) = &who.picture { return Some(url.clone()); }
    let token = access_token.filter(|t| !t.is_empty())?;
    let response = st.http.get("https://api.line.me/v2/profile").bearer_auth(token)
        .timeout(std::time::Duration::from_secs(4)).send().await.ok()?.error_for_status().ok()?;
    let profile: Value = response.json().await.ok()?;
    if profile["userId"].as_str()? != who.sub { return None; }
    profile["pictureUrl"].as_str().filter(|url| url.starts_with("https://")).map(str::to_owned)
}
/// Resolve missing photos only for accounts visible to this reviewer.
pub async fn fill_review_pictures(st: &AppState, rows: &mut [Value]) -> AppResult<()> {
    let token = std::env::var("LINE_PROFILE_ACCESS_TOKEN").ok().filter(|s| !s.is_empty())
        .unwrap_or_else(|| st.cfg.channel_access_token.clone());
    if token.is_empty() { return Ok(()); }
    for batch in rows.chunks_mut(8) {
        let mut tasks = tokio::task::JoinSet::new();
        for (index, row) in batch.iter().enumerate() {
            if row["picture_url"].as_str().is_some() { continue; }
            let Some(user) = row["line_user_id"].as_str() else { continue };
            if user.len() != 33 || !user.starts_with('U') || !user[1..].bytes().all(|b| b.is_ascii_hexdigit()) { continue; }
            let request = st.http.get(format!("{API}/v2/bot/profile/{user}")).bearer_auth(&token)
                .timeout(std::time::Duration::from_secs(3));
            tasks.spawn(async move {
                let profile: Value = request.send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
                let picture = profile["pictureUrl"].as_str()?.to_owned();
                picture.starts_with("https://").then_some((index, picture))
            });
        }
        while let Some(result) = tasks.join_next().await {
            if let Ok(Some((index, picture))) = result {
                let row = &mut batch[index];
                sqlx::query("UPDATE line_accounts SET picture_url=$1 WHERE id=$2 AND picture_url IS NULL")
                    .bind(&picture).bind(row["id"].as_i64()).execute(&st.db).await?;
                row["picture_url"] = Value::String(picture);
            }
        }
    }
    Ok(())
}
/// Process only confirmation pushes queued by committed account approvals.
pub async fn run_link_pushes(st: AppState) {
    let token = std::env::var("LINE_LINK_CONFIRMATION_TOKEN").ok()
        .filter(|s| !s.is_empty()).unwrap_or_else(|| st.cfg.channel_access_token.clone());
    if token.is_empty() { return; }
    loop {
        match deliver_next_link_push(&st, &token).await {
            Ok(true) => continue,
            Ok(false) => (),
            Err(e) => tracing::warn!("link confirmation queue: {e:?}"),
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
}

async fn deliver_next_link_push(st: &AppState, token: &str) -> AppResult<bool> {
    let mut tx = st.db.begin().await?;
    let now = now_ms();
    let row: Option<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT id, payload, retry_key::text, created_at FROM line_outbox
         WHERE NOT sent AND next_try_at <= $1 ORDER BY next_try_at, id LIMIT 1 FOR UPDATE SKIP LOCKED"
    ).bind(now).fetch_optional(&mut *tx).await?;
    let Some((id, payload, key, created)) = row else { return Ok(false) };
    let mut retry_at: Option<i64> = None;
    let mut sent = false;
    let error = if now - created >= 86_400_000 {
        Some("Confirmation retry window expired".to_owned())
    } else {
        let result = st.http.post(format!("{API}/v2/bot/message/push"))
            .bearer_auth(token).header("X-Line-Retry-Key", key)
            .header("Content-Type", "application/json").body(payload).send().await;
        match result {
            Ok(r) if r.status().is_success() || (r.status().as_u16() == 409 && r.headers().contains_key("x-line-accepted-request-id")) => {
                sent = true;
                None
            }
            Ok(r) => {
                if r.status().is_server_error() || r.status().as_u16() == 429 {
                    retry_at = Some(now + (now - created).clamp(30_000, 900_000));
                }
                Some(format!("LINE HTTP {}", r.status().as_u16()))
            }
            Err(e) => {
                retry_at = Some(now + (now - created).clamp(30_000, 900_000));
                Some(e.to_string())
            }
        }
    };
    sqlx::query("UPDATE line_outbox SET sent=$2, error=$3, next_try_at=$4 WHERE id=$1")
        .bind(id).bind(sent).bind(error).bind(retry_at).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
}
