//! เส้นทาง API ขั้นที่ 2: ล็อกอิน/ผูกบัญชี, ข้อมูลอ้างอิง, รายการ OT ของพนักงาน, LINE webhook
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};

use crate::{
    auth::{is_local_request, new_session, password_matches_async, supervisor_departments, supervisor_factories, token_from, valid_login_username, Actor, SESSION_TTL_MS},
    error::{AppError, AppResult},
    i18n::norm_lang,
    line::{self, Target},
    ot,
    otcalc::minutes_to_hours,
    state::{audit, now_ms, AppState},
    webhook::{apply_lang, employee_line_id, handle_event, user_lang},
};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/config", get(config))
        .route("/api/dev/login", post(dev_login))
        .route("/api/dev/users", get(dev_users))
        .route("/api/auth/liff", post(auth_liff))
        .route("/api/auth/login", post(password_login))
        .route("/api/auth/emp-lookup", post(emp_lookup))
        .route("/api/auth/link-request", post(link_request))
        .route("/api/me", get(me))
        .route("/api/my/lang", put(my_lang))
        .route("/api/my/credentials", put(change_credentials))
        .route("/api/logout", post(logout))
        .route("/api/factories", get(factories))
        .route("/api/projects", get(projects))
        .route("/api/my/entries", get(my_entries))
        .route("/api/my/start-status", get(my_start_status))
        .route("/api/my/current", get(my_current))
        .route("/api/my/summary", get(my_summary))
        .route("/api/entries", post(start_entry))
        .route("/api/entries/:id", get(get_entry))
        .route("/api/entries/:id/photos", post(add_photo))
        .route("/api/entries/:id/notes", post(add_note))
        .route("/api/entries/:id/breaks", post(add_break))
        .route("/api/entries/:id/preview-finish", post(preview_finish))
        .route("/api/entries/:id/finish", post(finish_entry))
        .route("/api/entries/:id/time-fix", post(time_fix))
        .route("/api/photos/:id", get(photo_file))
        .route("/api/line/webhook", post(line_webhook))
        .merge(crate::admin::routes())
        .fallback(|| async { AppError::not_found("ไม่พบเส้นทาง") })
        .layer(DefaultBodyLimit::max(20 * 1024 * 1024))
        .with_state(state)
}

/// อ่าน JSON จาก body (ว่าง = {}) — ข้อความผิดพลาดเป็นภาษาไทยเหมือนระบบเดิม
pub(crate) fn parse<T: DeserializeOwned>(body: &Bytes) -> AppResult<T> {
    let raw: &[u8] = if body.is_empty() { b"{}" } else { body };
    serde_json::from_slice(raw).map_err(|_| AppError::bad("ข้อมูลที่ส่งมาไม่ถูกต้อง"))
}
fn session_cookie(token: &str, cross_site: bool) -> String {
    let same_site = if cross_site { "SameSite=None; Secure" } else { "SameSite=Lax" };
    format!("ot_session={token}; Path=/; HttpOnly; {same_site}; Max-Age={}", SESSION_TTL_MS / 1000)
}
fn with_cookie(cookie: String, body: Value) -> Response {
    ([(header::SET_COOKIE, cookie)], Json(body)).into_response()
}
fn dev_allowed(st: &AppState, headers: &HeaderMap) -> bool {
    st.cfg.dev && is_local_request(headers)
}

// ---------- สถานะระบบ ----------
async fn health(State(st): State<AppState>) -> (StatusCode, Json<Value>) {
    let tables: Result<i64, _> = sqlx::query_scalar("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = current_schema()").fetch_one(&st.db).await;
    let c = &st.cfg;
    let line = json!({ "webhookSecret": !c.channel_secret.is_empty(), "messagingToken": !c.channel_access_token.is_empty(), "liffId": !c.liff_id.is_empty(), "loginChannelId": !c.login_channel_id.is_empty() });
    match tables {
        Ok(n) => (StatusCode::OK, Json(json!({ "ok": true, "dev": c.dev, "line": line, "db": "postgres", "tables": n }))),
        Err(e) => {
            tracing::error!("health: {e}");
            (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "ok": false, "db": "postgres" })))
        }
    }
}
/// ค่าที่หน้า LIFF ต้องใช้ (ไม่ใช่ความลับ)
async fn config(State(st): State<AppState>) -> Json<Value> {
    Json(json!({ "liffId": st.cfg.liff_id }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PasswordLoginReq { username: Option<String>, password: Option<String> }

async fn password_login(State(st): State<AppState>, body: Bytes) -> AppResult<Response> {
    let r: PasswordLoginReq = parse(&body)?;
    let username = r.username.unwrap_or_default().trim().to_ascii_lowercase();
    let password = r.password.unwrap_or_default();
    if !valid_login_username(&username) || password.is_empty() || password.len() > 1024 {
        return Err(AppError::unauthorized());
    }
    let account: Option<(i64, Option<String>, bool)> = sqlx::query_as(
        "SELECT id, password_hash, must_change_password FROM employees WHERE lower(login_username) = $1 AND active",
    ).bind(&username).fetch_optional(&st.db).await?;
    let stored_hash = account.as_ref().and_then(|(_, hash, _)| hash.clone());
    if !password_matches_async(password, stored_hash).await? {
        return Err(AppError::unauthorized());
    }
    let (id, _, must_change_password) = account.ok_or_else(AppError::unauthorized)?;
    let token = new_session(&st, id, "password").await?;
    Ok(with_cookie(session_cookie(&token, false), json!({ "ok": true, "token": token, "mustChangePassword": must_change_password })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CredentialsReq { current_password: Option<String>, login_username: Option<String>, new_password: Option<String> }

async fn change_credentials(State(st): State<AppState>, actor: Actor, headers: HeaderMap, body: Bytes) -> AppResult<Json<Value>> {
    let r: CredentialsReq = parse(&body)?;
    let password_changed = r.new_password.as_ref().is_some_and(|s| !s.is_empty());
    let current = r.current_password.filter(|s| !s.is_empty()).ok_or_else(|| AppError::bad("กรอกรหัสผ่านปัจจุบันก่อน"))?;
    let new_username = r.login_username.map(|s| s.trim().to_ascii_lowercase());
    let new_password = r.new_password.filter(|s| !s.is_empty());
    if new_username.is_none() && new_password.is_none() { return Err(AppError::bad("กรอกชื่อผู้ใช้ใหม่หรือรหัสผ่านใหม่")); }
    if actor.must_change_password && new_password.is_none() { return Err(AppError::bad("ต้องตั้งรหัสผ่านใหม่ก่อนเข้าใช้งาน")); }
    if new_username.as_deref().is_some_and(|u| !valid_login_username(u)) {
        return Err(AppError::bad("ชื่อผู้ใช้ต้องยาว 3–40 ตัว ใช้ได้เฉพาะ a-z, 0-9, จุด, ขีดกลาง และขีดล่าง"));
    }
    if new_password.as_ref().is_some_and(|p| p.len() < 10 || p.len() > 1024) {
        return Err(AppError::bad("รหัสผ่านใหม่ต้องยาวอย่างน้อย 10 ตัวอักษร"));
    }
    let mut tx = st.db.begin().await?;
    let stored: Option<String> = sqlx::query_scalar("SELECT password_hash FROM employees WHERE id = $1 FOR UPDATE")
        .bind(actor.id).fetch_optional(&mut *tx).await?.flatten();
    if !password_matches_async(current, stored).await? { return Err(AppError::unauthorized()); }
    if let Some(username) = &new_username {
        let taken: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM employees WHERE lower(login_username) = $1 AND id <> $2)")
            .bind(username).bind(actor.id).fetch_one(&mut *tx).await?;
        if taken { return Err(AppError::conflict("ชื่อผู้ใช้นี้ถูกใช้แล้ว")); }
    }
    let password_hash = match new_password { Some(p) => Some(crate::auth::password_hash_async(p).await?), None => None };
    sqlx::query("UPDATE employees SET login_username = COALESCE($1, login_username), password_hash = COALESCE($2, password_hash), must_change_password = CASE WHEN $2 IS NULL THEN must_change_password ELSE FALSE END, updated_at = $3 WHERE id = $4")
        .bind(&new_username).bind(password_hash).bind(now_ms()).bind(actor.id).execute(&mut *tx).await?;
    if let Some(token) = token_from(&headers) {
        sqlx::query("DELETE FROM sessions WHERE employee_id = $1 AND token <> $2").bind(actor.id).bind(token).execute(&mut *tx).await?;
    }
    audit(&mut tx, Some(actor.id), "auth.credentials.update", &actor.emp_code, json!({ "usernameChanged": new_username.is_some(), "passwordChanged": password_changed })).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- ล็อกอินสาธิต (เฉพาะโหมดพัฒนา และเรียกจากเครื่องนี้เอง) ----------
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DevLoginReq { emp_code: Option<String> }
async fn dev_login(State(st): State<AppState>, headers: HeaderMap, body: Bytes) -> AppResult<Response> {
    if !dev_allowed(&st, &headers) {
        return Err(AppError::not_found("ปิดใช้งาน (โหมดจริง หรือเข้าจากภายนอก)"));
    }
    let r: DevLoginReq = parse(&body)?;
    let id: Option<i64> = sqlx::query_scalar("SELECT id FROM employees WHERE emp_code = $1 AND active").bind(r.emp_code.unwrap_or_default()).fetch_optional(&st.db).await?;
    let token = new_session(&st, id.ok_or_else(|| AppError::bad("ไม่พบพนักงาน"))?, "dev").await?;
    Ok(with_cookie(session_cookie(&token, false), json!({ "ok": true, "token": token })))
}
async fn dev_users(State(st): State<AppState>, headers: HeaderMap) -> AppResult<Json<Vec<Value>>> {
    if !dev_allowed(&st, &headers) {
        return Err(AppError::not_found("ปิด"));
    }
    Ok(Json(sqlx::query_scalar("SELECT to_jsonb(t) FROM (SELECT emp_code, first_th, nickname, role, department, is_demo FROM employees WHERE active ORDER BY role DESC, emp_code) t").fetch_all(&st.db).await?))
}

// ---------- LIFF: แลก id token เป็น session (ต้องผูกบัญชีและได้รับการรับรองแล้ว) ----------
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiffReq { access_token: Option<String>, id_token: Option<String> }
async fn auth_liff(State(st): State<AppState>, body: Bytes) -> AppResult<Response> {
    let r: LiffReq = parse(&body)?;
    let who = line::verify_id_token(&st, r.id_token.as_deref().unwrap_or("")).await?;
    let lang = user_lang(&st, &who.sub).await?;
    if let Some(url) = line::login_picture(&st, &who, r.access_token.as_deref()).await {
        sqlx::query("UPDATE line_accounts SET picture_url = $2 WHERE line_user_id = $1 AND picture_url IS DISTINCT FROM $2")
            .bind(&who.sub).bind(url).execute(&st.db).await?;
    }
    let la: Option<(String, Option<i64>)> = sqlx::query_as("SELECT status, employee_id FROM line_accounts WHERE line_user_id = $1").bind(&who.sub).fetch_optional(&st.db).await?;
    match la {
        Some((status, Some(emp))) if status == "verified" => {
            let token = new_session(&st, emp, "liff").await?;
            Ok(with_cookie(session_cookie(&token, true), json!({ "linked": true, "token": token, "lang": lang })))
        }
        Some((status, _)) => Ok(Json(json!({ "linked": false, "status": status, "lang": lang })).into_response()),
        None => Ok(Json(json!({ "linked": false, "status": "none", "name": who.name, "lang": lang })).into_response()),
    }
}

// หน้าผูกบัญชี: กรอกแค่รหัส → แสดงชื่อจากรายชื่อพนักงานให้เจ้าตัวยืนยัน (คืนเฉพาะชื่อ/ชื่อเล่น/แผนก)
async fn emp_by_code(st: &AppState, code: &str) -> AppResult<Option<(String, String)>> {
    let row: Option<(Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT first_th, nickname, department FROM employees WHERE emp_code = $1 AND active").bind(code.trim()).fetch_optional(&st.db).await?;
    Ok(row.map(|(first, nick, dept)| {
        let first = first.unwrap_or_default();
        (match nick.filter(|n| !n.is_empty()) { Some(n) => format!("{first} ({n})"), None => first }, dept.unwrap_or_default())
    }))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LookupReq { emp_code: Option<String> }
async fn emp_lookup(State(st): State<AppState>, body: Bytes) -> AppResult<Json<Value>> {
    let r: LookupReq = parse(&body)?;
    let row: Option<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT first_th, nickname, department, first_en, last_en, nationality FROM employees WHERE emp_code = $1 AND active",
    ).bind(r.emp_code.as_deref().unwrap_or("").trim()).fetch_optional(&st.db).await?;
    Ok(Json(match row {
        Some((first_th, nickname, department, first_en, last_en, nationality)) => {
            let name = match nickname.filter(|n| !n.is_empty()) {
                Some(n) => format!("{} ({n})", first_th.unwrap_or_default()),
                None => first_th.unwrap_or_default(),
            };
            let name_en = [first_en, last_en].into_iter().flatten().filter(|part| !part.trim().is_empty()).collect::<Vec<_>>().join(" ");
            json!({ "found": true, "name": name, "nameEn": name_en, "department": department, "nationality": nationality })
        }
        None => json!({ "found": false }),
    }))
}

/// ขอผูกบัญชี: ยืนยันตัวตน LINE ด้วย id token (ไม่เชื่อ userId ที่หน้าเว็บส่งมาเอง) + รหัสพนักงาน → รอผู้ดูแลรับรอง
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkReq { access_token: Option<String>, id_token: Option<String>, dev_line_user_id: Option<String>, emp_code: Option<String>, display_name: Option<String>, lang: Option<String> }
async fn link_request(State(st): State<AppState>, headers: HeaderMap, body: Bytes) -> AppResult<Json<Value>> {
    let r: LinkReq = parse(&body)?;
    let (line_user_id, display_name, picture) = match (r.id_token.as_deref().filter(|t| !t.is_empty()), r.dev_line_user_id.filter(|u| !u.is_empty())) {
        (Some(t), _) => { let who = line::verify_id_token(&st, t).await?; let picture = line::login_picture(&st, &who, r.access_token.as_deref()).await; (who.sub, who.name, picture) }
        (None, Some(u)) if dev_allowed(&st, &headers) => (u, r.display_name.unwrap_or_default(), None),
        _ => return Err(AppError::bad("ข้อมูลไม่ครบ")),
    };
    let code = r.emp_code.as_deref().map(str::trim).filter(|c| !c.is_empty()).ok_or_else(|| AppError::bad("ข้อมูลไม่ครบ"))?;
    let (name, _) = emp_by_code(&st, code).await?.ok_or_else(|| AppError::bad("ไม่พบรหัสพนักงานนี้"))?;
    let mut tx = st.db.begin().await?;
    let written = sqlx::query(
        "INSERT INTO line_accounts(line_user_id, claimed_emp_code, display_name, status, requested_at, picture_url) VALUES ($1, $2, $3, 'pending', $4, $5)
         ON CONFLICT (line_user_id) DO UPDATE SET claimed_emp_code = EXCLUDED.claimed_emp_code, display_name = EXCLUDED.display_name, picture_url = COALESCE(EXCLUDED.picture_url, line_accounts.picture_url), status = 'pending', requested_at = EXCLUDED.requested_at
         WHERE line_accounts.status <> 'verified'",
    ).bind(&line_user_id).bind(code).bind(display_name).bind(now_ms()).bind(picture).execute(&mut *tx).await?;
    if written.rows_affected() == 0 {
        return Err(AppError::bad("บัญชีนี้ผูกแล้ว"));
    }
    // Take locks in the same order as verification: LINE account first, then employee.
    sqlx::query("SELECT pg_advisory_xact_lock(4, id::int) FROM employees WHERE emp_code = $1")
        .bind(code).execute(&mut *tx).await?;
    let linked: bool = sqlx::query_scalar("SELECT EXISTS (
        SELECT 1 FROM line_accounts l JOIN employees e ON e.id = l.employee_id
        WHERE e.emp_code = $1 AND l.status = 'verified')")
        .bind(code).fetch_one(&mut *tx).await?;
    if linked {
        return Err(AppError::bad("พนักงานนี้ผูกกับบัญชี LINE อื่นแล้ว"));
    }
    if let Some(l) = r.lang.as_deref().and_then(norm_lang) {
        sqlx::query("INSERT INTO line_prefs(line_user_id, lang, updated_at) VALUES ($1, $2, $3)
                     ON CONFLICT (line_user_id) DO UPDATE SET lang = EXCLUDED.lang, updated_at = EXCLUDED.updated_at")
            .bind(&line_user_id).bind(l).bind(now_ms()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "status": "pending", "name": name, "message": "ส่งคำขอแล้ว รอผู้ดูแลรับรองตัวตน" })))
}

async fn me(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Value>> {
    let profile: Value = sqlx::query_scalar(
        "SELECT jsonb_build_object('first_en', e.first_en, 'last_en', e.last_en, 'position', e.position,
                                   'lang', p.lang, 'linePicture', l.picture_url)
         FROM employees e LEFT JOIN line_accounts l ON l.employee_id = e.id AND l.status = 'verified'
         LEFT JOIN line_prefs p ON p.line_user_id = l.line_user_id WHERE e.id = $1"
    ).bind(actor.id).fetch_one(&st.db).await?;
    let mut v = serde_json::to_value(&actor).unwrap_or_default();
    for key in ["first_en", "last_en", "position", "lang", "linePicture"] {
        v[key] = profile[key].clone();
    }
    v["supervisorFactories"] = json!(supervisor_factories(&st, &actor).await?);
    v["supervisorDepartments"] = json!(supervisor_departments(&st, &actor).await?);
    Ok(Json(v))
}
#[derive(Deserialize)]
struct LangReq { lang: Option<String> }
/// ผู้ใช้เลือกภาษาในหน้าเว็บ → จำไว้ + เปลี่ยน rich menu ใน LINE ให้ตรงกัน (ถ้าผูกบัญชี LINE แล้ว)
async fn my_lang(State(st): State<AppState>, actor: Actor, body: Bytes) -> AppResult<Json<Value>> {
    let r: LangReq = parse(&body)?;
    let lang = r.lang.as_deref().and_then(norm_lang).ok_or_else(|| AppError::bad("ภาษาไม่ถูกต้อง"))?;
    let line_id = employee_line_id(&st, actor.id).await?;
    if let Some(l) = &line_id {
        apply_lang(&st, l, lang, true).await?;
    }
    Ok(Json(json!({ "ok": true, "lang": lang, "saved": line_id.is_some() })))
}
async fn logout(State(st): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(t) = token_from(&headers) {
        sqlx::query("DELETE FROM sessions WHERE token = $1").bind(t).execute(&st.db).await?;
    }
    Ok(with_cookie("ot_session=; Path=/; Max-Age=0".into(), json!({ "ok": true })))
}

// ---------- ข้อมูลอ้างอิง (ต้องล็อกอิน) ----------
async fn factories(State(st): State<AppState>, _actor: Actor) -> AppResult<Json<Vec<Value>>> {
    Ok(Json(sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM (SELECT f.*, COALESCE((SELECT jsonb_agg(jsonb_build_object('id', a.id, 'name', a.name) ORDER BY a.id) FROM areas a WHERE a.factory_id = f.id AND a.active), '[]'::jsonb) AS areas
         FROM factories f WHERE f.active ORDER BY f.id) t",
    ).fetch_all(&st.db).await?))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectsQuery { factory_id: Option<i64> }
async fn projects(State(st): State<AppState>, _actor: Actor, Query(q): Query<ProjectsQuery>) -> AppResult<Json<Vec<Value>>> {
    // ระบุโรงงาน = โครงการที่ใช้เริ่มงานได้ของโรงงานนั้น · ไม่ระบุ = ทั้งหมดรวมแม่แบบ (หน้าจัดการ)
    Ok(Json(sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM (SELECT p.*, f.name AS factory_name,
           COALESCE((SELECT jsonb_agg(to_jsonb(j) ORDER BY j.sort_order, j.seq_no) FROM jobs j WHERE j.project_id = p.id), '[]'::jsonb) AS jobs
         FROM projects p LEFT JOIN factories f ON f.id = p.factory_id
         WHERE ($1::bigint IS NULL OR (p.factory_id = $1 AND p.active)) ORDER BY p.is_template, p.id) t",
    ).bind(q.factory_id).fetch_all(&st.db).await?))
}

// ---------- พนักงาน: รายการ OT ของฉัน / เริ่ม / รูป / คืบหน้า / จบ ----------
async fn my_entries(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Vec<Value>>> {
    Ok(Json(ot::my_entries(&st.db, actor.id).await?))
}
async fn my_start_status(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Value>> {
    let mut conn = st.db.acquire().await?;
    let waiting = ot::awaiting_supervisor(&mut conn, actor.id).await?;
    Ok(Json(json!({ "waiting": waiting.map(|(entry_no, status)| json!({ "entryNo": entry_no, "status": status })) })))
}
async fn my_current(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Value>> {
    Ok(Json(match ot::current_entry(&st.db, actor.id).await? {
        Some((id, _)) => ot::get_entry(&st.db, id).await?,
        None => Value::Null,
    }))
}
async fn my_summary(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Value>> {
    let s = ot::my_summary(&st.db, actor.id).await?;
    Ok(Json(json!({ "approvedMinutes": s.approved_minutes, "approvedHours": minutes_to_hours(s.approved_minutes), "pendingMinutes": s.pending_minutes, "pendingHours": minutes_to_hours(s.pending_minutes), "days": s.days })))
}
async fn start_entry(State(st): State<AppState>, actor: Actor, body: Bytes) -> AppResult<Response> {
    let (id, duplicate) = ot::start_entry(&st, &actor, parse(&body)?).await?;
    let mut v = ot::get_entry(&st.db, id).await?;
    v["duplicate"] = json!(duplicate);
    Ok((if duplicate { StatusCode::OK } else { StatusCode::CREATED }, Json(v)).into_response())
}
async fn get_entry(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    let v = ot::get_entry(&st.db, id).await?;
    if !ot::can_view(&st, &actor, v["employee_id"].as_i64().unwrap_or(-1), v["factory_id"].as_i64().unwrap_or(-1)).await? {
        return Err(AppError::forbidden("ไม่มีสิทธิ์"));
    }
    Ok(Json(v))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PhotoReq { phase: Option<String>, data_url: Option<String>, client_key: Option<String> }
async fn add_photo(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Response> {
    let r: PhotoReq = parse(&body)?;
    let photo = ot::decode_data_url(r.data_url.as_deref().unwrap_or(""))?;
    let (pid, phase, duplicate) = ot::add_photo(&st, &actor, id, ot::AddPhoto { phase: r.phase.as_deref().unwrap_or(""), photo, source: "liff", line_message_id: None, client_key: r.client_key }).await?;
    Ok((if duplicate { StatusCode::OK } else { StatusCode::CREATED }, Json(json!({ "id": pid, "phase": phase, "duplicate": duplicate }))).into_response())
}
#[derive(Deserialize)]
struct NoteReq { note: Option<String> }
async fn add_note(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    let r: NoteReq = parse(&body)?;
    ot::add_note(&st, &actor, id, r.note.as_deref().unwrap_or("")).await?;
    Ok(Json(json!({ "ok": true })))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BreakReq { started_at: Option<i64>, ended_at: Option<i64> }
async fn add_break(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    let r: BreakReq = parse(&body)?;
    ot::add_break(&st, &actor, id, r.started_at.unwrap_or(0), r.ended_at.unwrap_or(0)).await?;
    Ok(Json(json!({ "ok": true })))
}
async fn preview_finish(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>) -> AppResult<Json<Value>> {
    Ok(Json(ot::preview_finish(&st, &actor, id).await?))
}
async fn finish_entry(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    let done = ot::finish_entry(&st, &actor, id, parse(&body)?).await?;
    let mut v = ot::get_entry(&st.db, id).await?;
    if !done.duplicate {
        // ข้อความสรุปกลับทาง LINE (ถ้าผูกบัญชี) — ส่งไม่สำเร็จไม่ทำให้การจบงานล้ม
        if let Some(line_id) = employee_line_id(&st, actor.id).await? {
            let lang = user_lang(&st, &line_id).await?.unwrap_or_else(|| "th".into());
            let hours = v["hours_reported"].as_str().unwrap_or("0.00").to_string();
            if let Err(e) = line::send(&st, Target::Push(&line_id), vec![line::summary_message(&v, &lang, done.break_minutes, &hours)]).await {
                tracing::warn!("line summary: {}", e.msg);
            }
        }
    }
    v["duplicate"] = json!(done.duplicate);
    Ok(Json(v))
}
async fn time_fix(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    ot::request_time_fix(&st, &actor, id, parse(&body)?).await?;
    Ok(Json(json!({ "ok": true })))
}
/// ไฟล์รูปหลักฐาน — ดูได้เฉพาะคนที่ดูรายการนั้นได้
async fn photo_file(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>) -> AppResult<Response> {
    let row: Option<(String, String, i64, i64)> = sqlx::query_as("SELECT ph.file_path, ph.mime, e.employee_id, e.factory_id FROM photos ph JOIN ot_entries e ON e.id = ph.entry_id WHERE ph.id = $1").bind(id).fetch_optional(&st.db).await?;
    let (path, mime, emp, factory) = row.ok_or_else(|| AppError::not_found("ไม่พบรูป"))?;
    if !ot::can_view(&st, &actor, emp, factory).await? {
        return Err(AppError::forbidden("ไม่มีสิทธิ์"));
    }
    let bytes = tokio::fs::read(st.data_dir.join(path)).await.map_err(|_| AppError::not_found("ไม่พบไฟล์รูป"))?;
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "private, max-age=3600".to_string())], bytes).into_response())
}

// ---------- LINE webhook ----------
async fn line_webhook(State(st): State<AppState>, headers: HeaderMap, body: Bytes) -> AppResult<Json<Value>> {
    let sig = headers.get("x-line-signature").and_then(|v| v.to_str().ok());
    if !line::verify_signature(&body, sig, &st.cfg.channel_secret) {
        return Err(AppError::new(StatusCode::UNAUTHORIZED, "ลายเซ็นไม่ถูกต้อง"));
    }
    let payload: Value = serde_json::from_slice(&body).map_err(|_| AppError::bad("JSON ไม่ถูกต้อง"))?;
    for ev in payload["events"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        if line::seen_event(&st, ev).await? {
            continue;
        }
        // event หนึ่งพังไม่ควรทำให้ทั้งชุดถูก LINE ส่งซ้ำ (event อื่นถูกบันทึกว่ารับแล้ว)
        if let Err(e) = handle_event(&st, ev).await {
            tracing::error!("line event: {}", e.msg);
        }
    }
    Ok(Json(json!({ "ok": true })))
}
