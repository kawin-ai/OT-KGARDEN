//! การตอบ event จาก LINE — แชทส่วนตัวและกลุ่ม (พฤติกรรมเดียวกับระบบเดิม)
use serde_json::Value;

use crate::{
    auth::Actor,
    error::AppResult,
    i18n::{is_menu_word, is_summary_word, norm_lang, tr, LANGS},
    line::{self, Target},
    ot,
    otcalc::minutes_to_hours,
    state::{get_setting, now_ms, AppState},
};

pub async fn user_lang(st: &AppState, line_user_id: &str) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT lang FROM line_prefs WHERE line_user_id = $1").bind(line_user_id).fetch_optional(&st.db).await?)
}
pub async fn save_lang(st: &AppState, line_user_id: &str, lang: &str) -> AppResult<()> {
    sqlx::query("INSERT INTO line_prefs(line_user_id, lang, updated_at) VALUES ($1, $2, $3) ON CONFLICT (line_user_id) DO UPDATE SET lang = EXCLUDED.lang, updated_at = EXCLUDED.updated_at")
        .bind(line_user_id).bind(lang).bind(now_ms()).execute(&st.db).await?;
    Ok(())
}
/// เลือกภาษา: บันทึก + เปลี่ยน rich menu ของคนนั้นเป็นภาษาเดียวกัน (ถ้าสร้าง rich menu แล้ว)
pub async fn apply_lang(st: &AppState, line_user_id: &str, lang: &str, link_menu: bool) -> AppResult<()> {
    save_lang(st, line_user_id, lang).await?;
    if link_menu {
        if let Some(rm) = get_setting(&st.db, &format!("richmenu_{lang}")).await? {
            line::link_rich_menu(st, line_user_id, &rm).await;
        }
    }
    Ok(())
}
/// ภาษาของผู้ใช้: ที่เคยเลือก → ภาษาของแอป LINE (ครั้งแรก แล้วจำไว้) → ไทย
async fn lang_of(st: &AppState, line_user_id: &str) -> AppResult<String> {
    if let Some(l) = user_lang(st, line_user_id).await? {
        return Ok(l);
    }
    let l = line::profile_language(st, line_user_id).await.and_then(|l| norm_lang(&l));
    if let Some(l) = l {
        save_lang(st, line_user_id, l).await?;
    }
    Ok(l.unwrap_or("th").to_string())
}
/// LINE userId ของพนักงานที่ผูกและรับรองแล้ว
pub async fn employee_line_id(st: &AppState, employee_id: i64) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT line_user_id FROM line_accounts WHERE employee_id = $1 AND status = 'verified'").bind(employee_id).fetch_optional(&st.db).await?)
}

/// ค่า lang=xx จากข้อมูล postback ("lang=lo" หรือ "a=1&lang=lo")
fn postback_lang(ev: &Value) -> Option<&'static str> {
    ev["postback"]["data"].as_str()?.split('&').find_map(|kv| kv.strip_prefix("lang=")).and_then(norm_lang)
}

pub async fn handle_event(st: &AppState, ev: &Value) -> AppResult<()> {
    let src_type = ev["source"]["type"].as_str().unwrap_or("");
    if src_type == "group" || src_type == "room" {
        return handle_group_event(st, ev).await;
    }
    // แชทส่วนตัว — unfollow ไม่มี replyToken จึงไม่ต้องทำอะไร
    let (Some(uid), Some(reply_token)) = (ev["source"]["userId"].as_str(), ev["replyToken"].as_str()) else { return Ok(()) };
    let typ = ev["type"].as_str().unwrap_or("");
    // เปลี่ยนภาษาจากแถบภาษาใน rich menu — ทำได้แม้ยังไม่ผูกบัญชี · ไม่ตอบข้อความ (เมนูเปลี่ยนให้เห็นเองแล้ว)
    if typ == "postback" {
        if let Some(l) = postback_lang(ev) {
            apply_lang(st, uid, l, true).await?;
        }
        return Ok(());
    }
    let lang = lang_of(st, uid).await?;
    // แชทส่วนตัวมี rich menu แสดงตลอด → บอทไม่ส่งข้อความต้อนรับ/การ์ดเมนู (แชทนี้ HR ใช้คุยกับคนจริงด้วย)
    if typ == "follow" {
        let live = get_setting(&st.db, "richmenu_live").await?.as_deref() == Some("1");
        return apply_lang(st, uid, &lang, live).await;
    }
    let Some(actor) = sqlx::query_as::<_, Actor>(
        "SELECT e.id, e.emp_code, e.role, e.first_th, e.last_th, e.nickname, e.department, e.branch, e.is_demo
         FROM line_accounts l JOIN employees e ON e.id = l.employee_id WHERE l.line_user_id = $1 AND l.status = 'verified' AND e.active",
    ).bind(uid).fetch_optional(&st.db).await? else {
        return Ok(()); // ยังไม่ผูกบัญชี: หน้า OT (LIFF) พาไปผูกเองเมื่อกดเมนู
    };
    let reply = |msg: String| line::send(st, Target::Reply(reply_token), vec![line::text(msg)]);
    if typ != "message" {
        return Ok(());
    }
    match ev["message"]["type"].as_str() {
        // รูปจากแชท: ผูกกับรายการที่กำลังทำอยู่เท่านั้น เพื่อให้ระบุชัดว่าอยู่ในรายการใด
        Some("image") => {
            let Some((entry_id, entry_no)) = ot::current_entry(&st.db, actor.id).await? else {
                return reply(tr(&lang, "noCurrent", &[])).await;
            };
            let msg_id = ev["message"]["id"].as_str().unwrap_or("");
            let saved = match line::fetch_message_content(st, msg_id).await {
                Ok((bytes, mime)) => match ot::check_photo(ot::Photo { mime, bytes }) {
                    Ok(photo) => ot::add_photo(st, &actor, entry_id, ot::AddPhoto { phase: "during", photo, source: "chat", line_message_id: Some(msg_id), client_key: None }).await.map(|_| ()).map_err(|e| e.msg),
                    Err(e) => Err(e.msg),
                },
                Err(e) => Err(e),
            };
            match saved {
                Ok(()) => reply(tr(&lang, "photoSaved", &[("no", &entry_no)])).await,
                Err(e) => reply(tr(&lang, "photoFailed", &[("err", &e)])).await,
            }
        }
        Some("text") if is_summary_word(ev["message"]["text"].as_str().unwrap_or("")) => {
            let s = ot::my_summary(&st.db, actor.id).await?;
            reply(tr(&lang, "mySummary", &[("a", &minutes_to_hours(s.approved_minutes)), ("p", &minutes_to_hours(s.pending_minutes))])).await
        }
        _ => Ok(()),
    }
}

// ---------- กลุ่ม / ห้องแชทหลายคน ----------
// บอทเงียบในกลุ่ม ตอบเฉพาะคำเรียกเมนูหรือเมื่อถูกแท็ก · ไม่เปิดเผยชั่วโมง/สถานะบัญชีของใครในกลุ่ม
// · รูปที่ส่งในกลุ่มไม่บันทึกเป็นหลักฐาน OT · ทักทายตอนเข้ากลุ่ม 3 ภาษา · ปุ่มเมนูใช้ภาษาของคนที่เรียก ลิงก์ไม่ล็อกภาษา
async fn handle_group_event(st: &AppState, ev: &Value) -> AppResult<()> {
    let s = &ev["source"];
    let group_id = s["groupId"].as_str();
    let Some(chat_id) = group_id.or(s["roomId"].as_str()) else { return Ok(()) };
    let typ = ev["type"].as_str().unwrap_or("");
    let t = now_ms();
    let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM line_groups WHERE chat_id = $1").bind(chat_id).fetch_optional(&st.db).await?;
    if typ == "leave" {
        if let Some(id) = existing {
            sqlx::query("UPDATE line_groups SET active = FALSE, left_at = $1, last_event_at = $1 WHERE id = $2").bind(t).bind(id).execute(&st.db).await?;
        }
        return Ok(());
    }
    match existing {
        None => {
            let name = match group_id { Some(g) => line::group_name(st, g).await, None => None };
            sqlx::query("INSERT INTO line_groups(chat_id, chat_type, name, joined_at, last_event_at) VALUES ($1, $2, $3, $4, $4) ON CONFLICT (chat_id) DO NOTHING")
                .bind(chat_id).bind(s["type"].as_str().unwrap_or("group")).bind(name).bind(t).execute(&st.db).await?;
        }
        Some(id) if typ == "join" => {
            let name = match group_id { Some(g) => line::group_name(st, g).await, None => None };
            sqlx::query("UPDATE line_groups SET active = TRUE, joined_at = $1, left_at = NULL, last_event_at = $1, name = COALESCE($2, name) WHERE id = $3").bind(t).bind(name).bind(id).execute(&st.db).await?;
        }
        Some(id) => {
            sqlx::query("UPDATE line_groups SET active = TRUE, last_event_at = $1 WHERE id = $2").bind(t).bind(id).execute(&st.db).await?;
        }
    }
    let Some(reply_token) = ev["replyToken"].as_str() else { return Ok(()) };
    if typ == "join" {
        let hello = LANGS.iter().map(|l| tr(l, "groupJoin", &[])).collect::<Vec<_>>().join("\n\n");
        return line::send(st, Target::Reply(reply_token), vec![line::text(hello), line::menu_message(st, "th", false)]).await;
    }
    if typ != "message" || ev["message"]["type"].as_str() != Some("text") {
        return Ok(()); // รูป สติกเกอร์ คนเข้า-ออก ฯลฯ: เงียบ
    }
    let text = ev["message"]["text"].as_str().unwrap_or("").trim();
    let mentioned = ev["message"]["mention"]["mentionees"].as_array().is_some_and(|m| m.iter().any(|x| x["isSelf"].as_bool() == Some(true)));
    if !mentioned && !is_menu_word(text) {
        return Ok(());
    }
    let lang = match s["userId"].as_str() { Some(u) => user_lang(st, u).await?, None => None }.unwrap_or_else(|| "th".into());
    let mut msgs = Vec::new();
    if mentioned && is_summary_word(text) {
        msgs.push(line::text(tr(&lang, "groupPrivate", &[])));
    }
    msgs.push(line::menu_message(st, &lang, false));
    line::send(st, Target::Reply(reply_token), msgs).await
}
