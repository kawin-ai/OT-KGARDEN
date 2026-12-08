//! เส้นทาง API ขั้นที่ 3: หัวหน้า (ตรวจรับรอง), ผู้บริหาร (dashboard/ส่งออก), ผู้ดูแลระบบ (พนักงาน/LINE/โครงการ/นำเข้า/ตั้งค่า)
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    auth::{password_hash_async, supervisor_departments, valid_login_username, Actor},
    error::{AppError, AppResult},
    importer,
    otcalc::{hhmm_to_minutes, Policy},
    reports::{self, FilterQuery, Filters},
    review,
    routes::parse,
    state::{audit, now_ms, AppState},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/review/counts", get(review_counts))
        .route("/api/review/queue", get(review_queue))
        .route("/api/entries/:id/decide", post(decide))
        .route("/api/entries/:id/set-times", post(set_times))
        .route("/api/dashboard", get(dashboard))
        .route("/api/dashboard/detail-report", get(detail_report))
        .route("/api/dashboard/options", get(dashboard_options))
        .route("/api/export.csv", get(export_csv))
        .route("/api/admin/employees", get(employees))
        .route("/api/admin/employees/:id", put(update_employee))
        .route("/api/admin/import/preview", post(import_preview))
        .route("/api/admin/import/commit", post(import_commit))
        .route("/api/review/employee-positions", get(employee_positions))
        .route("/api/admin/line-accounts", get(line_accounts))
        .route("/api/admin/line-accounts/:id/verify", post(verify_line_account))
        .route("/api/admin/line-groups", get(line_groups))
        .route("/api/admin/line-groups/:id", put(update_line_group))
        .route("/api/admin/factories", post(create_factory))
        .route("/api/admin/factories/:id/areas", post(create_area))
        .route("/api/admin/projects", post(create_project))
        .route("/api/admin/projects/:id", put(update_project))
        .route("/api/admin/projects/:id/jobs", post(create_job))
        .route("/api/admin/jobs/:id", put(update_job))
        .route("/api/admin/audit", get(audit_log))
        .route("/api/admin/settings", get(settings).put(update_settings))
}

// ---------- ตัวช่วยอ่านค่าจาก JSON ----------
/// ข้อความที่ตัดช่องว่างแล้ว (ว่าง/ไม่มี = None)
fn text(b: &Value, key: &str) -> Option<String> {
    b[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}
/// เลข id — รับทั้งตัวเลขและข้อความตัวเลข (หน้าเว็บส่งค่าจาก <select> เป็นข้อความ)
fn int(b: &Value, key: &str) -> Option<i64> {
    b[key].as_i64().or_else(|| b[key].as_str().and_then(|s| s.trim().parse().ok()))
}
fn hhmm(b: &Value, key: &str) -> AppResult<Option<String>> {
    match text(b, key) {
        Some(v) => {
            hhmm_to_minutes(&v).map_err(|_| AppError::bad("เวลาต้องเป็นรูปแบบ ชช:นน"))?;
            Ok(Some(v))
        }
        None => Ok(None),
    }
}
/// ตัวเลือกเวลาเลิกงาน "18:30,19:00" → ตรวจทุกค่าแล้วคืนแบบไม่มีช่องว่าง
fn end_options(b: &Value) -> AppResult<Option<String>> {
    let Some(v) = text(b, "plannedEndOptions") else { return Ok(None) };
    let parts: Vec<&str> = v.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() || parts.iter().any(|p| hhmm_to_minutes(p).is_err()) {
        return Err(AppError::bad("ตัวเลือกเวลาเลิกงานต้องเป็น ชช:นน คั่นด้วยจุลภาค"));
    }
    Ok(Some(parts.join(",")))
}
async fn exists(st: &AppState, table: &'static str, id: i64) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, i64>(&format!("SELECT id FROM {table} WHERE id = $1")).bind(id).fetch_optional(&st.db).await?.is_some())
}
fn ok() -> Json<Value> {
    Json(json!({ "ok": true }))
}

// ---------- หัวหน้า: รายการรอตรวจของโรงงานที่รับผิดชอบ + ตัดสิน ----------
#[derive(Deserialize)]
struct QueueQuery { status: Option<String> }
async fn review_counts(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Value>> {
    let stages = match actor.role.as_str() {
        "supervisor" => vec!["pending", "working"],
        "hr" | "admin" => vec!["pending", "pending_hr", "working"],
        _ => return Err(AppError::forbidden("ไม่มีสิทธิ์")),
    };
    let departments = if actor.role == "supervisor" {
        Some(supervisor_departments(&st, &actor).await?)
    } else { None };
    let (line, pending, pending_hr, working): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM line_accounts l LEFT JOIN employees e ON e.emp_code = l.claimed_emp_code
             WHERE l.status = 'pending' AND ($1::text[] IS NULL OR e.department = ANY($1))),
            count(*) FILTER (WHERE o.status = 'pending'),
            count(*) FILTER (WHERE o.status = 'pending_hr'),
            count(*) FILTER (WHERE o.status = 'working')
         FROM ot_entries o JOIN employees e ON e.id = o.employee_id
         WHERE o.status = ANY($2) AND ($1 IS NULL OR e.department = ANY($1))"
    ).bind(departments).bind(stages).fetch_one(&st.db).await?;
    Ok(Json(json!({ "line": line, "pending": pending, "pending_hr": pending_hr, "working": working, "total": line + pending + pending_hr })))
}
async fn review_queue(State(st): State<AppState>, actor: Actor, Query(q): Query<QueueQuery>) -> AppResult<Json<Vec<Value>>> {
    if !["supervisor", "hr", "admin"].contains(&actor.role.as_str()) { return Err(AppError::forbidden("ไม่มีสิทธิ์")); }
    review::flag_forgotten(&st.db, now_ms()).await?;
    let status = q.status.filter(|s| !s.is_empty()).unwrap_or_else(|| if actor.role == "hr" { "pending_hr".into() } else { "pending".into() });
    let query = FilterQuery { status: Some(status).filter(|s| s != "all"), ..Default::default() };
    let f = if actor.role == "supervisor" {
        Filters { departments: Some(supervisor_departments(&st, &actor).await?), ..query.into_filters()? }
    } else { query.into_filters()? };
    Ok(Json(reports::filtered_entries(&st.db, &f).await?))
}
async fn decide(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    if !["supervisor", "hr", "admin"].contains(&actor.role.as_str()) { return Err(AppError::forbidden("ไม่มีสิทธิ์")); }
    review::decide(&st, &actor, id, parse(&body)?).await?;
    Ok(ok())
}
async fn set_times(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    if !["supervisor", "hr", "admin"].contains(&actor.role.as_str()) { return Err(AppError::forbidden("ไม่มีสิทธิ์")); }
    review::set_times(&st, &actor, id, parse(&body)?).await?;
    Ok(ok())
}

// ---------- ผู้บริหาร: dashboard + ส่งออก ----------
async fn dashboard(State(st): State<AppState>, actor: Actor, Query(q): Query<FilterQuery>) -> AppResult<Json<Value>> {
    actor.need("executive")?;
    review::flag_forgotten(&st.db, now_ms()).await?;
    Ok(Json(reports::dashboard(&st.db, &q.into_filters()?).await?))
}
async fn detail_report(State(st): State<AppState>, actor: Actor, Query(q): Query<FilterQuery>) -> AppResult<Json<Vec<Value>>> {
    actor.need("executive")?;
    Ok(Json(reports::entries_with_evidence(&st.db, &q.into_filters()?, true).await?))
}
async fn dashboard_options(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Value>> {
    actor.need("executive")?;
    Ok(Json(reports::options(&st.db).await?))
}
async fn export_csv(State(st): State<AppState>, actor: Actor, Query(q): Query<FilterQuery>) -> AppResult<Response> {
    actor.need("executive")?;
    let f = q.into_filters()?;
    let csv = reports::entries_csv(&st.db, &f).await?;
    let name = format!("attachment; filename=\"ot-export-{}_{}.csv\"", f.date_from.as_deref().unwrap_or("all"), f.date_to.as_deref().unwrap_or("all"));
    Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()), (header::CONTENT_DISPOSITION, name)], csv).into_response())
}

// ---------- ผู้ดูแลระบบ: พนักงาน ----------
async fn employees(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Vec<Value>>> {
    if !["admin", "hr", "executive"].contains(&actor.role.as_str()) { return Err(AppError::forbidden("ไม่มีสิทธิ์")); }
    Ok(Json(sqlx::query_scalar(
        "SELECT to_jsonb(t) - 'password_hash' FROM (SELECT e.*,
           COALESCE((SELECT jsonb_agg(s.factory_id ORDER BY s.factory_id) FROM supervisor_factories s WHERE s.employee_id = e.id), '[]'::jsonb) AS factory_ids,
           COALESCE((SELECT jsonb_agg(s.department ORDER BY s.department) FROM supervisor_departments s WHERE s.employee_id = e.id), '[]'::jsonb) AS managed_departments,
           (SELECT l.status FROM line_accounts l WHERE l.employee_id = e.id ORDER BY l.id DESC LIMIT 1) AS line_status
         FROM employees e ORDER BY e.is_demo, e.emp_code) t",
    ).fetch_all(&st.db).await?))
}
async fn update_employee(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    if !["admin", "hr", "executive"].contains(&actor.role.as_str()) { return Err(AppError::forbidden("ไม่มีสิทธิ์")); }
    let b: Value = parse(&body)?;
    let role = text(&b, "role");
    if role.as_deref().is_some_and(|r| !["employee", "supervisor", "executive", "hr", "admin"].contains(&r)) {
        return Err(AppError::bad("บทบาทไม่ถูกต้อง"));
    }
    let active = b["active"].as_bool().or_else(|| b["active"].as_i64().map(|n| n != 0));
    // กันผู้ดูแลล็อกตัวเองออกจากระบบ (ลดสิทธิ์หรือปิดบัญชีตัวเอง)
    if id == actor.id && (role.as_deref().is_some_and(|r| r != "admin") || active == Some(false)) {
        return Err(AppError::bad("เปลี่ยนบทบาทหรือปิดบัญชีของตนเองไม่ได้"));
    }
    if actor.role != "admin" {
        if id == actor.id { return Err(AppError::forbidden("แก้บัญชีของตนเองได้ที่หน้าตั้งค่าบัญชี")); }
        if role.as_deref().is_some_and(|r| !["employee", "supervisor", "hr"].contains(&r)) {
            return Err(AppError::forbidden("HR/ผู้บริหารกำหนดได้เฉพาะพนักงาน หัวหน้าแผนก และ HR"));
        }
        let target_role: Option<String> = sqlx::query_scalar("SELECT role FROM employees WHERE id = $1").bind(id).fetch_optional(&st.db).await?;
        if target_role.as_deref().is_some_and(|r| ["admin", "executive"].contains(&r)) {
            return Err(AppError::forbidden("ไม่สามารถแก้บัญชีผู้บริหารหรือผู้ดูแลระบบได้"));
        }
    }
    let factory_ids: Option<Vec<i64>> = match &b["factoryIds"] {
        Value::Array(a) => Some(a.iter().map(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).ok_or_else(|| AppError::bad("โรงงานไม่ถูกต้อง"))).collect::<AppResult<_>>()?),
        _ => None,
    };
    let department_names: Option<Vec<String>> = match &b["departmentNames"] {
        Value::Array(a) => Some(a.iter().map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).ok_or_else(|| AppError::bad("แผนกไม่ถูกต้อง"))).collect::<AppResult<_>>()?),
        _ => None,
    };
    let login_username = text(&b, "loginUsername").map(|s| s.to_ascii_lowercase());
    if login_username.as_deref().is_some_and(|u| !valid_login_username(u)) {
        return Err(AppError::bad("ชื่อผู้ใช้ต้องยาว 3–40 ตัว ใช้ได้เฉพาะ a-z, 0-9, จุด, ขีดกลาง และขีดล่าง"));
    }
    let new_password = text(&b, "newPassword");
    if new_password.as_ref().is_some_and(|p| p.len() < 10 || p.len() > 1024) {
        return Err(AppError::bad("รหัสผ่านเริ่มต้นต้องยาวอย่างน้อย 10 ตัวอักษร"));
    }
    let password_hash = match &new_password { Some(p) => Some(password_hash_async(p.clone()).await?), None => None };
    let mut tx = st.db.begin().await?;
    if let Some(username) = &login_username {
        let taken: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM employees WHERE lower(login_username) = $1 AND id <> $2)")
            .bind(username).bind(id).fetch_one(&mut *tx).await?;
        if taken { return Err(AppError::conflict("ชื่อผู้ใช้นี้ถูกใช้แล้ว")); }
    }
    let n = sqlx::query("UPDATE employees SET role = COALESCE($1, role), active = COALESCE($2, active), login_username = COALESCE($3, login_username), password_hash = COALESCE($4, password_hash), must_change_password = CASE WHEN $4 IS NULL THEN must_change_password ELSE TRUE END, updated_at = $5 WHERE id = $6")
        .bind(&role).bind(active).bind(&login_username).bind(&password_hash).bind(now_ms()).bind(id).execute(&mut *tx).await?.rows_affected();
    if n == 0 {
        return Err(AppError::not_found("ไม่พบพนักงาน"));
    }
    if let Some(ids) = &factory_ids {
        let known: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM factories WHERE id = ANY($1)").bind(ids).fetch_one(&mut *tx).await?;
        let mut uniq = ids.clone();
        uniq.sort_unstable();
        uniq.dedup();
        if known != uniq.len() as i64 {
            return Err(AppError::bad("ไม่พบโรงงาน"));
        }
        sqlx::query("DELETE FROM supervisor_factories WHERE employee_id = $1").bind(id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO supervisor_factories(employee_id, factory_id) SELECT $1, UNNEST($2::bigint[])").bind(id).bind(&uniq).execute(&mut *tx).await?;
    }
    if let Some(names) = &department_names {
        let mut uniq = names.clone();
        uniq.sort();
        uniq.dedup();
        let known: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT department) FROM employees WHERE department = ANY($1)").bind(&uniq).fetch_one(&mut *tx).await?;
        if known != uniq.len() as i64 { return Err(AppError::bad("ไม่พบแผนก")); }
        sqlx::query("DELETE FROM supervisor_departments WHERE employee_id = $1").bind(id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO supervisor_departments(employee_id, department) SELECT $1, UNNEST($2::text[])").bind(id).bind(&uniq).execute(&mut *tx).await?;
    } else if role.as_deref().is_some_and(|r| r != "supervisor") {
        sqlx::query("DELETE FROM supervisor_departments WHERE employee_id = $1").bind(id).execute(&mut *tx).await?;
    } else if role.as_deref() == Some("supervisor") {
        let current: Option<String> = sqlx::query_scalar("SELECT department FROM employees WHERE id = $1").bind(id).fetch_optional(&mut *tx).await?.flatten();
        if let Some(dep) = current.filter(|d| !d.trim().is_empty()) {
            sqlx::query("INSERT INTO supervisor_departments(employee_id, department) VALUES ($1, $2) ON CONFLICT DO NOTHING").bind(id).bind(dep).execute(&mut *tx).await?;
        }
    }
    if active == Some(false) {
        sqlx::query("DELETE FROM sessions WHERE employee_id = $1").bind(id).execute(&mut *tx).await?;
    }
    if password_hash.is_some() { sqlx::query("DELETE FROM sessions WHERE employee_id = $1").bind(id).execute(&mut *tx).await?; }
    let mut audit_body = b;
    if let Some(obj) = audit_body.as_object_mut() { obj.remove("newPassword"); }
    audit(&mut tx, Some(actor.id), "admin.employee.update", &id.to_string(), audit_body).await?;
    tx.commit().await?;
    Ok(ok())
}

// ---------- ผู้ดูแลระบบ: นำเข้ารายชื่อจาก Excel (body = ไฟล์ .xlsx ดิบ) ----------
#[derive(Deserialize)]
struct ImportQuery { filename: Option<String> }
async fn import_preview(State(st): State<AppState>, actor: Actor, body: Bytes) -> AppResult<Json<Value>> {
    actor.need("admin")?; // ระบบเดิมเปิดให้ใครก็เรียกได้ — ที่นี่ต้องเป็นผู้ดูแล เพราะผลลัพธ์มีรายชื่อพนักงาน
    Ok(Json(importer::preview(&st.db, &body).await?))
}
async fn import_commit(State(st): State<AppState>, actor: Actor, Query(q): Query<ImportQuery>, body: Bytes) -> AppResult<Json<Value>> {
    actor.need("admin")?;
    let filename: String = q.filename.unwrap_or_default().chars().filter(|c| !c.is_control()).take(200).collect();
    Ok(Json(importer::commit(&st.db, &body, actor.id, &filename).await?))
}

// ---------- ผู้ดูแลระบบ: บัญชี LINE และกลุ่ม LINE ----------
async fn employee_positions(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Vec<Value>>> {
    let departments = match actor.role.as_str() {
        "supervisor" => Some(supervisor_departments(&st, &actor).await?),
        "hr" | "admin" => None,
        _ => return Err(AppError::forbidden("ไม่มีสิทธิ์")),
    };
    let rows = sqlx::query_scalar("SELECT to_jsonb(t) FROM (
        SELECT DISTINCT NULLIF(btrim(department), '') AS department, NULLIF(btrim(position), '') AS position
        FROM employees WHERE NOT is_demo AND ($1::text[] IS NULL OR department = ANY($1))
          AND (NULLIF(btrim(department), '') IS NOT NULL OR NULLIF(btrim(position), '') IS NOT NULL)
    ) t").bind(departments).fetch_all(&st.db).await?;
    Ok(Json(rows))
}
async fn line_accounts(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Vec<Value>>> {
    if !["supervisor", "hr", "admin"].contains(&actor.role.as_str()) { return Err(AppError::forbidden("ไม่มีสิทธิ์")); }
    let mut rows: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM (SELECT l.*, e.emp_code, e.first_th, c.title_th AS claimed_title, c.last_th AS claimed_last_th, c.first_en AS claimed_first_en, c.last_en AS claimed_last_en, c.position AS claimed_position, c.first_th AS claimed_first_th, c.nickname AS claimed_nickname, c.department AS claimed_department
         FROM line_accounts l LEFT JOIN employees e ON e.id = l.employee_id LEFT JOIN employees c ON c.emp_code = l.claimed_emp_code
         ORDER BY (l.status = 'pending') DESC, l.id DESC) t",
    ).fetch_all(&st.db).await?;
    if actor.role == "supervisor" {
        let departments = supervisor_departments(&st, &actor).await?;
        rows.retain(|r| r["claimed_department"].as_str().is_some_and(|d| departments.iter().any(|x| x == d)));
    }
    crate::line::fill_review_pictures(&st, &mut rows).await?;
    Ok(Json(rows))
}
async fn verify_line_account(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    if !["supervisor", "hr", "admin"].contains(&actor.role.as_str()) { return Err(AppError::forbidden("ไม่มีสิทธิ์")); }
    let b: Value = parse(&body)?;
    let mut tx = st.db.begin().await?;
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT claimed_emp_code, status FROM line_accounts WHERE id = $1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?;
    let (claimed, status) = row.ok_or_else(|| AppError::not_found("ไม่พบ"))?;
    if status != "pending" { return Err(AppError::bad("คำขอนี้ได้รับการตรวจแล้ว")); }
    let code = text(&b, "empCode").or(claimed.clone()).unwrap_or_default();
    if actor.role == "supervisor" {
        let department: Option<String> = sqlx::query_scalar("SELECT department FROM employees WHERE emp_code = $1 AND active").bind(&code).fetch_optional(&mut *tx).await?;
        let managed = supervisor_departments(&st, &actor).await?;
        if !department.is_some_and(|d| managed.contains(&d)) { return Err(AppError::forbidden("ไม่มีสิทธิ์รับรองบัญชีข้ามแผนก")); }
    }
    let (note, t) = (text(&b, "note"), now_ms());
    if b["action"].as_str() == Some("reject") {
        sqlx::query("UPDATE line_accounts SET status = 'rejected', employee_id = NULL, verified_by = $1, verified_at = $2, note = $3 WHERE id = $4").bind(actor.id).bind(t).bind(note).bind(id).execute(&mut *tx).await?;
    } else {
        let emp: Option<i64> = sqlx::query_scalar("SELECT id FROM employees WHERE emp_code = $1 AND active").bind(code).fetch_optional(&mut *tx).await?;
        let emp = emp.ok_or_else(|| AppError::bad("ไม่พบรหัสพนักงาน"))?;
        // ล็อกตามพนักงาน: รับรองสองบัญชีให้คนเดียวกันพร้อมกันจะไม่หลุด (มี unique index กันอีกชั้น)
        sqlx::query("SELECT pg_advisory_xact_lock(4, $1)").bind(emp as i32).execute(&mut *tx).await?;
        let other: Option<i64> = sqlx::query_scalar("SELECT id FROM line_accounts WHERE employee_id = $1 AND status = 'verified' AND id <> $2").bind(emp).bind(id).fetch_optional(&mut *tx).await?;
        if other.is_some() {
            return Err(AppError::bad("พนักงานนี้ผูกกับบัญชี LINE อื่นแล้ว"));
        }
        sqlx::query("UPDATE line_accounts SET employee_id = $1, status = 'verified', verified_by = $2, verified_at = $3, note = $4 WHERE id = $5").bind(emp).bind(actor.id).bind(t).bind(note).bind(id).execute(&mut *tx).await?;
        let (recipient, lang): (String, String) = sqlx::query_as(
            "SELECT l.line_user_id, COALESCE(p.lang, 'th') FROM line_accounts l
             LEFT JOIN line_prefs p USING (line_user_id) WHERE l.id = $1"
        ).bind(id).fetch_one(&mut *tx).await?;
        let message = crate::line::text(crate::i18n::tr(&lang, "linkVerified", &[]));
        let payload = json!({ "to": recipient, "messages": [message] });
        sqlx::query("INSERT INTO line_outbox(line_user_id, payload, created_at, retry_key, next_try_at)
                     VALUES ($1, $2, $3, gen_random_uuid(), $3)")
            .bind(recipient).bind(payload.to_string()).bind(t).execute(&mut *tx).await?;
    }
    audit(&mut tx, Some(actor.id), "admin.line.verify", &id.to_string(), b).await?;
    tx.commit().await?;
    Ok(ok())
}
async fn line_groups(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Vec<Value>>> {
    actor.need("admin")?;
    Ok(Json(sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM (SELECT g.*, f.name AS factory_name FROM line_groups g LEFT JOIN factories f ON f.id = g.factory_id ORDER BY g.active DESC, g.last_event_at DESC NULLS LAST) t",
    ).fetch_all(&st.db).await?))
}
async fn update_line_group(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    actor.need("admin")?;
    let b: Value = parse(&body)?;
    let factory = int(&b, "factoryId").filter(|f| *f > 0);
    if let Some(f) = factory {
        if !exists(&st, "factories", f).await? {
            return Err(AppError::bad("ไม่พบโรงงาน"));
        }
    }
    // ส่ง name มา (แม้ว่าง) = ตั้งชื่อใหม่ · ไม่ส่ง = คงชื่อเดิม
    let n = sqlx::query("UPDATE line_groups SET factory_id = $1, name = CASE WHEN $2 THEN $3 ELSE name END WHERE id = $4")
        .bind(factory).bind(b.get("name").is_some()).bind(text(&b, "name")).bind(id).execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(AppError::not_found("ไม่พบ"));
    }
    let mut conn = st.db.acquire().await?;
    audit(&mut conn, Some(actor.id), "admin.line.group", &id.to_string(), b).await?;
    Ok(ok())
}

// ---------- ผู้ดูแลระบบ: โรงงาน / พื้นที่ / โครงการ / JOB ----------
async fn create_factory(State(st): State<AppState>, actor: Actor, body: Bytes) -> AppResult<Response> {
    actor.need("admin")?;
    let b: Value = parse(&body)?;
    let (Some(code), Some(name)) = (text(&b, "code"), text(&b, "name")) else { return Err(AppError::bad("ต้องมีรหัสและชื่อ")) };
    let id: Option<i64> = sqlx::query_scalar("INSERT INTO factories(code, name) VALUES ($1, $2) ON CONFLICT (code) DO NOTHING RETURNING id").bind(&code).bind(name).fetch_optional(&st.db).await?;
    let id = id.ok_or_else(|| AppError::conflict("รหัสโรงงานนี้มีอยู่แล้ว"))?;
    let mut conn = st.db.acquire().await?;
    audit(&mut conn, Some(actor.id), "admin.factory.create", &id.to_string(), b).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))).into_response())
}
async fn create_area(State(st): State<AppState>, actor: Actor, Path(factory): Path<i64>, body: Bytes) -> AppResult<Response> {
    actor.need("admin")?;
    let b: Value = parse(&body)?;
    let name = text(&b, "name").ok_or_else(|| AppError::bad("ต้องมีชื่อพื้นที่"))?;
    if !exists(&st, "factories", factory).await? {
        return Err(AppError::not_found("ไม่พบโรงงาน"));
    }
    let id: i64 = sqlx::query_scalar("INSERT INTO areas(factory_id, name) VALUES ($1, $2) RETURNING id").bind(factory).bind(name).fetch_one(&st.db).await?;
    let mut conn = st.db.acquire().await?;
    audit(&mut conn, Some(actor.id), "admin.area.create", &id.to_string(), b).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))).into_response())
}
fn check_policy(b: &Value) -> AppResult<(Option<String>, Option<String>)> {
    let break_mode = text(b, "breakMode");
    if break_mode.as_deref().is_some_and(|m| m != "reported" && m != "none") {
        return Err(AppError::bad("วิธีคิดเวลาพักไม่ถูกต้อง"));
    }
    let rounding = text(b, "rounding");
    if rounding.as_deref().is_some_and(|r| r != "none" && Policy::rounding_from_str(r).is_none()) {
        return Err(AppError::bad("การปัดเวลาไม่ถูกต้อง"));
    }
    Ok((break_mode, rounding))
}
async fn create_project(State(st): State<AppState>, actor: Actor, body: Bytes) -> AppResult<Response> {
    actor.need("admin")?;
    let b: Value = parse(&body)?;
    let name = text(&b, "name").ok_or_else(|| AppError::bad("ต้องมีชื่อโครงการ"))?;
    let factory = int(&b, "factoryId").filter(|f| *f > 0);
    if let Some(f) = factory {
        if !exists(&st, "factories", f).await? {
            return Err(AppError::bad("ไม่พบโรงงาน"));
        }
    }
    let (break_mode, rounding) = check_policy(&b)?;
    // ไม่ระบุโรงงาน = แม่แบบ (ยังใช้เริ่มงานไม่ได้)
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO projects(factory_id, name, date_start, date_end, planned_start, planned_end_options, ot_window_start, ot_window_end, break_mode, rounding, is_template, note)
         VALUES ($1, $2, $3, $4, COALESCE($5, '17:00'), COALESCE($6, '18:30,19:00'), $7, $8, COALESCE($9, 'reported'), COALESCE($10, 'none'), $11, $12) RETURNING id",
    )
    .bind(factory).bind(name).bind(text(&b, "dateStart")).bind(text(&b, "dateEnd")).bind(hhmm(&b, "plannedStart")?).bind(end_options(&b)?)
    .bind(hhmm(&b, "otWindowStart")?).bind(hhmm(&b, "otWindowEnd")?).bind(break_mode).bind(rounding).bind(factory.is_none()).bind(text(&b, "note"))
    .fetch_one(&st.db).await?;
    let mut conn = st.db.acquire().await?;
    audit(&mut conn, Some(actor.id), "admin.project.create", &id.to_string(), b).await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))).into_response())
}
async fn update_project(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    actor.need("admin")?;
    let b: Value = parse(&body)?;
    let current: Option<Option<i64>> = sqlx::query_scalar("SELECT factory_id FROM projects WHERE id = $1").bind(id).fetch_optional(&st.db).await?;
    let current = current.ok_or_else(|| AppError::not_found("ไม่พบ"))?;
    // ส่ง factoryId มา (แม้ว่าง) = เปลี่ยนโรงงาน/ถอดเป็นแม่แบบ · ไม่ส่ง = คงเดิม
    let factory = if b.get("factoryId").is_some() { int(&b, "factoryId").filter(|f| *f > 0) } else { current };
    if let Some(f) = factory {
        if !exists(&st, "factories", f).await? {
            return Err(AppError::bad("ไม่พบโรงงาน"));
        }
    }
    let (break_mode, rounding) = check_policy(&b)?;
    sqlx::query(
        "UPDATE projects SET factory_id = $1, name = COALESCE($2, name), date_start = COALESCE($3, date_start), date_end = COALESCE($4, date_end),
           planned_start = COALESCE($5, planned_start), planned_end_options = COALESCE($6, planned_end_options),
           ot_window_start = COALESCE($7, ot_window_start), ot_window_end = COALESCE($8, ot_window_end),
           break_mode = COALESCE($9, break_mode), rounding = COALESCE($10, rounding), is_template = $11, active = COALESCE($12, active), note = COALESCE($13, note)
         WHERE id = $14",
    )
    .bind(factory).bind(text(&b, "name")).bind(text(&b, "dateStart")).bind(text(&b, "dateEnd")).bind(hhmm(&b, "plannedStart")?).bind(end_options(&b)?)
    .bind(hhmm(&b, "otWindowStart")?).bind(hhmm(&b, "otWindowEnd")?).bind(break_mode).bind(rounding).bind(factory.is_none()).bind(b["active"].as_bool()).bind(text(&b, "note")).bind(id)
    .execute(&st.db).await?;
    let mut conn = st.db.acquire().await?;
    audit(&mut conn, Some(actor.id), "admin.project.update", &id.to_string(), b).await?;
    Ok(ok())
}
async fn create_job(State(st): State<AppState>, actor: Actor, Path(project): Path<i64>, body: Bytes) -> AppResult<Response> {
    actor.need("admin")?;
    let b: Value = parse(&body)?;
    let name = text(&b, "name").ok_or_else(|| AppError::bad("ต้องมีชื่องาน"))?;
    if !exists(&st, "projects", project).await? {
        return Err(AppError::not_found("ไม่พบโครงการ"));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("SELECT id FROM projects WHERE id = $1 FOR UPDATE").bind(project).execute(&mut *tx).await?; // เลขลำดับถัดไปไม่ชนกัน
    let seq = match int(&b, "seqNo").filter(|n| *n > 0) {
        Some(n) => n,
        None => sqlx::query_scalar::<_, i64>("SELECT (COALESCE(MAX(seq_no), 0) + 1)::bigint FROM jobs WHERE project_id = $1").bind(project).fetch_one(&mut *tx).await?,
    };
    let id: Option<i64> = sqlx::query_scalar("INSERT INTO jobs(project_id, seq_no, name, detail, caution, sort_order) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (project_id, seq_no) DO NOTHING RETURNING id")
        .bind(project).bind(seq as i32).bind(name).bind(text(&b, "detail")).bind(text(&b, "caution")).bind(int(&b, "sortOrder").unwrap_or(seq) as i32)
        .fetch_optional(&mut *tx).await?;
    let id = id.ok_or_else(|| AppError::conflict("เลขลำดับ JOB นี้มีอยู่แล้ว"))?;
    audit(&mut tx, Some(actor.id), "admin.job.create", &id.to_string(), b).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))).into_response())
}
async fn update_job(State(st): State<AppState>, actor: Actor, Path(id): Path<i64>, body: Bytes) -> AppResult<Json<Value>> {
    actor.need("admin")?;
    let b: Value = parse(&body)?;
    let n = sqlx::query("UPDATE jobs SET name = COALESCE($1, name), detail = COALESCE($2, detail), caution = COALESCE($3, caution), sort_order = COALESCE($4, sort_order), active = COALESCE($5, active) WHERE id = $6")
        .bind(text(&b, "name")).bind(text(&b, "detail")).bind(text(&b, "caution")).bind(int(&b, "sortOrder").map(|n| n as i32)).bind(b["active"].as_bool()).bind(id)
        .execute(&st.db).await?.rows_affected();
    if n == 0 {
        return Err(AppError::not_found("ไม่พบ"));
    }
    let mut conn = st.db.acquire().await?;
    audit(&mut conn, Some(actor.id), "admin.job.update", &id.to_string(), b).await?;
    Ok(ok())
}

// ---------- ผู้ดูแลระบบ: ประวัติการใช้งาน และค่าตั้งค่า ----------
async fn audit_log(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Vec<Value>>> {
    actor.need("admin")?;
    Ok(Json(sqlx::query_scalar("SELECT to_jsonb(t) FROM (SELECT a.*, e.emp_code FROM audit_log a LEFT JOIN employees e ON e.id = a.actor_id ORDER BY a.id DESC LIMIT 200) t").fetch_all(&st.db).await?))
}
async fn settings(State(st): State<AppState>, actor: Actor) -> AppResult<Json<Vec<Value>>> {
    actor.need("admin")?;
    Ok(Json(sqlx::query_scalar("SELECT to_jsonb(s) FROM settings s ORDER BY key").fetch_all(&st.db).await?))
}
async fn update_settings(State(st): State<AppState>, actor: Actor, body: Bytes) -> AppResult<Json<Value>> {
    actor.need("admin")?;
    let b: Value = parse(&body)?;
    let Some(map) = b.as_object() else { return Err(AppError::bad("ข้อมูลที่ส่งมาไม่ถูกต้อง")) };
    let mut tx = st.db.begin().await?;
    for (k, v) in map {
        let value = match v {
            Value::Null => None,
            Value::String(s) => Some(s.clone()),
            other => Some(other.to_string()),
        };
        sqlx::query("INSERT INTO settings(key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value").bind(k).bind(value).execute(&mut *tx).await?;
    }
    let keys: Vec<&String> = map.keys().collect();
    audit(&mut tx, Some(actor.id), "admin.settings.update", "settings", json!({ "keys": keys })).await?;
    tx.commit().await?;
    Ok(ok())
}
