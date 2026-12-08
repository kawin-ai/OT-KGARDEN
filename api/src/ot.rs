//! กฎธุรกิจของรายการ OT ฝั่งพนักงาน: เริ่ม / รูป / คืบหน้า / พัก / จบ+ส่งตรวจ / ขอแก้เวลา
//! (ย้ายจาก server/ot.js ของระบบเดิม — การตรวจรับรองของหัวหน้าอยู่ขั้นถัดไป)
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool};

use crate::{
    auth::{supervisor_departments, Actor},
    error::{AppError, AppResult},
    i18n::buddhist_year,
    otcalc::{eligible_minutes, find_overlap, local_date, minutes_to_hours, BreakMode, Interval, Policy, Span},
    state::{audit, now_ms, AppState},
};

const MAX_PHOTO_BYTES: usize = 8 * 1024 * 1024;
const HOUR_MS: i64 = 3_600_000;

/// ฟิลด์ของรายการที่กฎธุรกิจใช้
#[derive(Debug, sqlx::FromRow)]
pub struct Entry {
    pub id: i64,
    pub entry_no: String,
    pub employee_id: i64,
    pub factory_id: i64,
    pub job_id: i64,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub status: String,
    pub locked: bool,
    pub client_key: Option<String>,
    pub reported_minutes: Option<i32>,
    pub approved_minutes: Option<i32>,
}
const ENTRY_COLS: &str = "id, entry_no, employee_id, factory_id, job_id, started_at, ended_at, status, locked, client_key, reported_minutes, approved_minutes";

pub(crate) async fn fetch_entry(conn: &mut PgConnection, id: i64) -> AppResult<Option<Entry>> {
    Ok(sqlx::query_as::<_, Entry>(&format!("SELECT {ENTRY_COLS} FROM ot_entries WHERE id = $1")).bind(id).fetch_optional(conn).await?)
}
/// รายการของพนักงานคนนี้เท่านั้น — ของคนอื่นตอบเหมือนไม่มี (ไม่บอกว่ามีอยู่)
async fn own_entry(conn: &mut PgConnection, actor: &Actor, id: i64) -> AppResult<Entry> {
    fetch_entry(conn, id).await?.filter(|e| e.employee_id == actor.id).ok_or_else(|| AppError::not_found("ไม่พบรายการ"))
}

/// ล็อกระดับ transaction ต่อพนักงาน: คำขอของคนเดียวกันที่มาพร้อมกันจะทำทีละคำขอ
pub(crate) async fn lock_employee(conn: &mut PgConnection, employee_id: i64) -> AppResult<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(1, $1)").bind(employee_id as i32).execute(conn).await?;
    Ok(())
}

pub struct Photo {
    pub mime: String,
    pub bytes: Vec<u8>,
}
/// รูปจากหน้าเว็บมาเป็น data URL (JPEG/PNG/WebP)
pub fn decode_data_url(s: &str) -> AppResult<Photo> {
    let bad = || AppError::bad("รูปต้องเป็น JPEG/PNG/WebP");
    let rest = s.strip_prefix("data:").ok_or_else(bad)?;
    let (mime, b64) = rest.split_once(";base64,").ok_or_else(bad)?;
    if !["image/jpeg", "image/png", "image/webp"].contains(&mime) {
        return Err(bad());
    }
    let bytes = STANDARD.decode(b64.trim()).map_err(|_| bad())?;
    check_photo(Photo { mime: mime.to_string(), bytes })
}
pub fn check_photo(p: Photo) -> AppResult<Photo> {
    if p.bytes.is_empty() {
        return Err(AppError::bad("รูปต้องเป็น JPEG/PNG/WebP"));
    }
    if p.bytes.len() > MAX_PHOTO_BYTES {
        return Err(AppError::bad("รูปใหญ่เกิน 8 MB"));
    }
    Ok(p)
}

pub struct PhotoMeta<'a> {
    pub phase: &'a str,
    pub source: &'a str,
    pub line_message_id: Option<&'a str>,
    pub client_key: Option<String>,
}

/// เขียนไฟล์รูปลงดิสก์แล้วบันทึกแถว photos — คืน id
async fn insert_photo(st: &AppState, conn: &mut PgConnection, e: &Entry, photo: &Photo, m: PhotoMeta<'_>) -> AppResult<i64> {
    let sha = hex::encode(Sha256::digest(&photo.bytes));
    let ext = if photo.mime.contains("png") { "png" } else if photo.mime.contains("webp") { "webp" } else { "jpg" };
    let t = now_ms();
    let rel = format!("photos/{}/{}-{t}-{}.{ext}", e.id, m.phase, &sha[..8]);
    let full = st.data_dir.join(&rel);
    if let Some(dir) = full.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    tokio::fs::write(&full, &photo.bytes).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO photos(entry_id, employee_id, job_id, phase, file_path, mime, bytes, sha256, source, line_message_id, client_key, uploaded_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) RETURNING id",
    )
    .bind(e.id).bind(e.employee_id).bind(e.job_id).bind(m.phase).bind(&rel).bind(&photo.mime).bind(photo.bytes.len() as i64).bind(&sha)
    .bind(m.source).bind(m.line_message_id).bind(m.client_key).bind(t)
    .fetch_one(&mut *conn).await?;
    sqlx::query("UPDATE ot_entries SET updated_at = $1 WHERE id = $2").bind(t).bind(e.id).execute(conn).await?;
    Ok(id)
}

pub(crate) async fn intervals(conn: &mut PgConnection, employee_id: i64, exclude: Option<i64>) -> AppResult<Vec<Interval>> {
    let rows: Vec<(i64, i64, Option<i64>)> = sqlx::query_as("SELECT id, started_at, ended_at FROM ot_entries WHERE employee_id = $1 AND status <> 'rejected' AND id <> $2")
        .bind(employee_id).bind(exclude.unwrap_or(-1))
        .fetch_all(conn).await?;
    Ok(rows.into_iter().map(|(id, s, e)| Interval { id: Some(id), started_at: s, ended_at: e }).collect())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartReq {
    pub factory_id: i64,
    pub project_id: i64,
    pub job_id: i64,
    pub area_id: Option<i64>,
    pub planned_end: Option<String>,
    pub client_key: Option<String>,
    pub before_photo: Option<String>,
}

/// เริ่มงาน OT — ต้องมีรูปก่อนทำงาน 1 รูป (ส่งมาพร้อมกัน) · คืน (id, ซ้ำหรือไม่)
pub async fn awaiting_supervisor(conn: &mut PgConnection, employee_id: i64) -> AppResult<Option<(String, String)>> {
    Ok(sqlx::query_as("SELECT entry_no, status FROM ot_entries WHERE employee_id = $1
        AND (status = 'pending' OR (status = 'returned' AND supervisor_approved_by IS NULL))
        ORDER BY started_at DESC, id DESC LIMIT 1")
        .bind(employee_id).fetch_optional(conn).await?)
}

pub async fn start_entry(st: &AppState, actor: &Actor, r: StartReq) -> AppResult<(i64, bool)> {
    let client_key = r.client_key.filter(|k| !k.is_empty());
    let mut tx = st.db.begin().await?;
    lock_employee(&mut tx, actor.id).await?;
    // กดซ้ำ/เน็ตหลุดแล้วส่งใหม่ด้วย clientKey เดิม → คืนรายการเดิม ไม่สร้างซ้ำ
    if let Some(k) = &client_key {
        if let Some((id, owner)) = sqlx::query_as::<_, (i64, i64)>("SELECT id, employee_id FROM ot_entries WHERE client_key = $1").bind(k).fetch_optional(&mut *tx).await? {
            return if owner == actor.id { Ok((id, true)) } else { Err(AppError::conflict("clientKey นี้ถูกใช้แล้ว")) };
        }
    }
    let photo = decode_data_url(r.before_photo.as_deref().ok_or_else(|| AppError::bad("ต้องแนบรูปก่อนทำงานอย่างน้อย 1 รูป"))?)?;

    #[derive(sqlx::FromRow)]
    struct JobRow { active: bool, p_active: bool, is_template: bool, factory_id: Option<i64>, planned_start: String, planned_end_options: String }
    let job = sqlx::query_as::<_, JobRow>(
        "SELECT j.active, p.active AS p_active, p.is_template, p.factory_id, p.planned_start, p.planned_end_options
         FROM jobs j JOIN projects p ON p.id = j.project_id WHERE j.id = $1 AND j.project_id = $2",
    ).bind(r.job_id).bind(r.project_id).fetch_optional(&mut *tx).await?
        .filter(|j| j.active && j.p_active)
        .ok_or_else(|| AppError::bad("ไม่พบ JOB หรือปิดใช้งานแล้ว"))?;
    let Some(job_factory) = job.factory_id.filter(|_| !job.is_template) else {
        return Err(AppError::bad("โครงการนี้ยังไม่กำหนดโรงงาน ใช้เริ่มงานไม่ได้"));
    };
    if job_factory != r.factory_id {
        return Err(AppError::bad("JOB นี้ไม่ได้อยู่ในโรงงานที่เลือก"));
    }
    if let Some(a) = r.area_id {
        let ok: Option<i64> = sqlx::query_scalar("SELECT id FROM areas WHERE id = $1 AND factory_id = $2").bind(a).bind(r.factory_id).fetch_optional(&mut *tx).await?;
        if ok.is_none() {
            return Err(AppError::bad("พื้นที่ทำงานไม่อยู่ในโรงงานนี้"));
        }
    }
    let planned_end = r.planned_end.filter(|p| !p.is_empty());
    if let Some(pe) = &planned_end {
        if !job.planned_end_options.split(',').any(|o| o.trim() == pe) {
            return Err(AppError::bad("เวลาเลิกตามแผนไม่อยู่ในตัวเลือก"));
        }
    }
    if let Some(no) = sqlx::query_scalar::<_, String>("SELECT entry_no FROM ot_entries WHERE employee_id = $1 AND status = 'working'").bind(actor.id).fetch_optional(&mut *tx).await? {
        return Err(AppError::conflict(format!("ยังมีงานที่กำลังทำอยู่ ({no}) ต้องจบงานเดิมก่อน")));
    }
    if awaiting_supervisor(&mut tx, actor.id).await?.is_some() {
        return Err(AppError::conflict("รอหัวหน้าแผนกอนุมัติ OT เดิมก่อนเริ่มงานใหม่"));
    }
    let t = now_ms();
    // ตอนเริ่มรู้เฉพาะเวลาเริ่ม: ตรวจว่าไม่มีรายการเดิมครอบเวลานี้ (ตอนจบจะตรวจทั้งช่วงอีกครั้ง)
    let existing = intervals(&mut tx, actor.id, None).await?;
    if find_overlap(&Interval { id: None, started_at: t, ended_at: Some(t + 1) }, &existing).is_some() {
        return Err(AppError::conflict("ช่วงเวลาทับซ้อนกับรายการเดิม"));
    }
    // เลขที่รายการ OT-<พ.ศ.>-00001 เรียงต่อกัน — ล็อกกันสองคนได้เลขเดียวกัน
    sqlx::query("SELECT pg_advisory_xact_lock(2, 0)").execute(&mut *tx).await?;
    let prefix = format!("OT-{}-", buddhist_year(t));
    let last: Option<String> = sqlx::query_scalar("SELECT entry_no FROM ot_entries WHERE entry_no LIKE $1 ORDER BY id DESC LIMIT 1").bind(format!("{prefix}%")).fetch_optional(&mut *tx).await?;
    let n = last.and_then(|l| l[prefix.len()..].parse::<i64>().ok()).unwrap_or(0) + 1;
    let entry_no = format!("{prefix}{n:05}");
    let e = sqlx::query_as::<_, Entry>(&format!(
        "INSERT INTO ot_entries(entry_no, employee_id, factory_id, project_id, job_id, area_id, work_date, planned_start, planned_end, started_at, status, client_key, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'working', $11, $10, $10) RETURNING {ENTRY_COLS}"
    ))
    .bind(&entry_no).bind(actor.id).bind(r.factory_id).bind(r.project_id).bind(r.job_id).bind(r.area_id).bind(local_date(t))
    .bind(&job.planned_start).bind(&planned_end).bind(t).bind(&client_key)
    .fetch_one(&mut *tx).await?;
    insert_photo(st, &mut tx, &e, &photo, PhotoMeta { phase: "before", source: "liff", line_message_id: None, client_key: client_key.map(|k| format!("{k}:before")) }).await?;
    audit(&mut tx, Some(actor.id), "ot.start", &entry_no, json!({ "factoryId": r.factory_id, "projectId": r.project_id, "jobId": r.job_id })).await?;
    tx.commit().await?;
    Ok((e.id, false))
}

/// รายการเต็มพร้อมรูป/พัก/บันทึก/ประวัติ เป็น JSON (ชื่อฟิลด์ตามคอลัมน์ เหมือนระบบเดิม)
pub async fn get_entry(db: &PgPool, id: i64) -> AppResult<Value> {
    let v: Option<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM (
           SELECT e.*, j.seq_no AS job_seq, j.name AS job_name, f.name AS factory_name, p.name AS project_name, a.name AS area_name,
                  emp.emp_code, emp.first_th, emp.last_th, emp.nickname, emp.department, emp.branch,
                  COALESCE((SELECT jsonb_agg(to_jsonb(x) ORDER BY x.id) FROM (SELECT id, phase, mime, bytes, source, uploaded_at FROM photos WHERE entry_id = e.id) x), '[]'::jsonb) AS photos,
                  COALESCE((SELECT jsonb_agg(to_jsonb(x) ORDER BY x.id) FROM breaks x WHERE x.entry_id = e.id), '[]'::jsonb) AS breaks,
                  COALESCE((SELECT jsonb_agg(to_jsonb(x) ORDER BY x.id) FROM progress_notes x WHERE x.entry_id = e.id), '[]'::jsonb) AS notes,
                  COALESCE((SELECT jsonb_agg(to_jsonb(x) ORDER BY x.id) FROM (
                     SELECT ap.*, ae.first_th AS actor_name, ae.emp_code AS actor_code FROM approvals ap JOIN employees ae ON ae.id = ap.actor_id WHERE ap.entry_id = e.id) x), '[]'::jsonb) AS history
           FROM ot_entries e JOIN jobs j ON j.id = e.job_id JOIN factories f ON f.id = e.factory_id JOIN projects p ON p.id = e.project_id
           LEFT JOIN areas a ON a.id = e.area_id JOIN employees emp ON emp.id = e.employee_id WHERE e.id = $1) t",
    ).bind(id).fetch_optional(db).await?;
    v.map(with_hours).ok_or_else(|| AppError::not_found("ไม่พบรายการ"))
}

/// เติมชั่วโมงทศนิยม (hours_reported / hours_approved) จากนาที
fn with_hours(mut v: Value) -> Value {
    let h = |x: &Value| x.as_i64().map(minutes_to_hours).map(Value::from).unwrap_or(Value::Null);
    let (r, a) = (h(&v["reported_minutes"]), h(&v["approved_minutes"]));
    v["hours_reported"] = r;
    v["hours_approved"] = a;
    v
}

/// ใครดูรายการนี้ได้: เจ้าของ, ผู้บริหาร/HR ขึ้นไป, หัวหน้าของแผนกนั้น
pub async fn can_view(st: &AppState, actor: &Actor, employee_id: i64, _factory_id: i64) -> AppResult<bool> {
    if employee_id == actor.id || actor.has_role("executive") {
        return Ok(true);
    }
    if actor.role != "supervisor" { return Ok(false); }
    let department: Option<String> = sqlx::query_scalar("SELECT department FROM employees WHERE id = $1")
        .bind(employee_id).fetch_optional(&st.db).await?.flatten();
    let managed = supervisor_departments(st, actor).await?;
    Ok(department.is_some_and(|d| managed.contains(&d)))
}

/// รายการ OT ของพนักงาน (ใหม่สุดก่อน)
pub async fn my_entries(db: &PgPool, employee_id: i64) -> AppResult<Vec<Value>> {
    let rows: Vec<Value> = sqlx::query_scalar(
        "SELECT to_jsonb(t) FROM (
           SELECT e.*, j.seq_no AS job_seq, j.name AS job_name, f.name AS factory_name, f.code AS factory_code, p.name AS project_name,
                  EXISTS(SELECT 1 FROM photos ph WHERE ph.entry_id = e.id AND ph.phase = 'before') AS has_before,
                  EXISTS(SELECT 1 FROM photos ph WHERE ph.entry_id = e.id AND ph.phase = 'after') AS has_after
           FROM ot_entries e JOIN jobs j ON j.id = e.job_id JOIN factories f ON f.id = e.factory_id JOIN projects p ON p.id = e.project_id
           WHERE e.employee_id = $1 ORDER BY e.work_date DESC, e.started_at DESC) t",
    ).bind(employee_id).fetch_all(db).await?;
    Ok(rows.into_iter().map(with_hours).collect())
}

pub struct MySummary {
    pub approved_minutes: i64,
    pub pending_minutes: i64,
    pub days: i64,
}
pub async fn my_summary(db: &PgPool, employee_id: i64) -> AppResult<MySummary> {
    let (a, p, d): (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(approved_minutes) FILTER (WHERE status = 'approved'), 0)::bigint,
                COALESCE(SUM(reported_minutes) FILTER (WHERE status IN ('pending','pending_hr')), 0)::bigint,
                COUNT(DISTINCT work_date) FILTER (WHERE status = 'approved')
         FROM ot_entries WHERE employee_id = $1",
    ).bind(employee_id).fetch_one(db).await?;
    Ok(MySummary { approved_minutes: a, pending_minutes: p, days: d })
}

pub struct AddPhoto<'a> {
    pub phase: &'a str,
    pub photo: Photo,
    pub source: &'a str,
    pub line_message_id: Option<&'a str>,
    pub client_key: Option<String>,
}
/// เพิ่มรูปเข้ารายการ — คืน (id รูป, phase, ซ้ำหรือไม่)
pub async fn add_photo(st: &AppState, actor: &Actor, entry_id: i64, p: AddPhoto<'_>) -> AppResult<(i64, String, bool)> {
    let client_key = p.client_key.filter(|k| !k.is_empty());
    let mut tx = st.db.begin().await?;
    let dup: Option<(i64, String)> = sqlx::query_as("SELECT id, phase FROM photos WHERE entry_id = $1 AND (($2::text IS NOT NULL AND client_key = $2) OR ($3::text IS NOT NULL AND line_message_id = $3))")
        .bind(entry_id).bind(&client_key).bind(p.line_message_id).fetch_optional(&mut *tx).await?;
    if let Some((id, phase)) = dup {
        return Ok((id, phase, true));
    }
    let e = fetch_entry(&mut tx, entry_id).await?.ok_or_else(|| AppError::not_found("ไม่พบรายการ"))?;
    if e.employee_id != actor.id && !actor.has_role("admin") {
        return Err(AppError::forbidden("ไม่มีสิทธิ์"));
    }
    if !["before", "during", "after"].contains(&p.phase) {
        return Err(AppError::bad("ประเภทรูปไม่ถูกต้อง"));
    }
    if e.locked || e.status == "approved" || e.status == "rejected" {
        return Err(AppError::bad("รายการถูกล็อกแล้ว"));
    }
    let id = insert_photo(st, &mut tx, &e, &p.photo, PhotoMeta { phase: p.phase, source: p.source, line_message_id: p.line_message_id, client_key }).await?;
    tx.commit().await?;
    Ok((id, p.phase.to_string(), false))
}

pub async fn add_note(st: &AppState, actor: &Actor, entry_id: i64, note: &str) -> AppResult<()> {
    let note: String = note.trim().chars().take(2000).collect();
    if note.is_empty() {
        return Err(AppError::bad("ต้องมีข้อความ"));
    }
    let mut c = st.db.acquire().await?;
    let e = own_entry(&mut c, actor, entry_id).await?;
    if e.locked {
        return Err(AppError::bad("รายการถูกล็อกแล้ว"));
    }
    sqlx::query("INSERT INTO progress_notes(entry_id, note, created_at) VALUES ($1, $2, $3)").bind(entry_id).bind(note).bind(now_ms()).execute(&mut *c).await?;
    Ok(())
}

pub async fn add_break(st: &AppState, actor: &Actor, entry_id: i64, started_at: i64, ended_at: i64) -> AppResult<()> {
    let mut c = st.db.acquire().await?;
    let e = own_entry(&mut c, actor, entry_id).await?;
    if e.locked {
        return Err(AppError::bad("รายการถูกล็อกแล้ว"));
    }
    if started_at <= 0 || ended_at <= started_at {
        return Err(AppError::bad("ช่วงพักไม่ถูกต้อง"));
    }
    if started_at < e.started_at || e.ended_at.is_some_and(|end| ended_at > end) {
        return Err(AppError::bad("ช่วงพักต้องอยู่ในช่วงทำงาน"));
    }
    sqlx::query("INSERT INTO breaks(entry_id, started_at, ended_at) VALUES ($1, $2, $3)").bind(entry_id).bind(started_at).bind(ended_at).execute(&mut *c).await?;
    Ok(())
}

pub(crate) struct Calc {
    pub minutes: i64,
    pub break_minutes: i64,
}
/// นาทีที่เข้าเงื่อนไข OT ของรายการ ตามนโยบายโครงการและช่วงพักที่รายงาน (end_override = เวลาจบสมมติ ใช้ตอนแสดงสรุปก่อนกดจบ)
pub(crate) async fn compute(conn: &mut PgConnection, entry_id: i64, end_override: Option<i64>) -> AppResult<Calc> {
    let (start, end, ws, we, bm, rounding): (i64, Option<i64>, Option<String>, Option<String>, String, String) = sqlx::query_as(
        "SELECT e.started_at, e.ended_at, p.ot_window_start, p.ot_window_end, p.break_mode, p.rounding FROM ot_entries e JOIN projects p ON p.id = e.project_id WHERE e.id = $1",
    ).bind(entry_id).fetch_one(&mut *conn).await?;
    let breaks: Vec<(i64, Option<i64>)> = sqlx::query_as("SELECT started_at, ended_at FROM breaks WHERE entry_id = $1").bind(entry_id).fetch_all(conn).await?;
    let spans: Vec<Span> = breaks.iter().map(|(s, e)| Span { started_at: Some(*s), ended_at: *e }).collect();
    let policy = Policy { window_start: ws, window_end: we, break_mode: if bm == "none" { BreakMode::None } else { BreakMode::Reported }, rounding: Policy::rounding_from_str(&rounding) };
    let seg = Span { started_at: Some(start), ended_at: end_override.or(end) };
    Ok(Calc {
        minutes: eligible_minutes(&seg, &spans, &policy)?,
        break_minutes: breaks.iter().filter_map(|(s, e)| e.map(|e| (e - s) / 60_000)).sum(),
    })
}

/// สรุปก่อนยืนยันจบงาน (ไม่เขียนฐานข้อมูล)
pub async fn preview_finish(st: &AppState, actor: &Actor, entry_id: i64) -> AppResult<Value> {
    let mut c = st.db.acquire().await?;
    let e = own_entry(&mut c, actor, entry_id).await?;
    let end = e.ended_at.unwrap_or_else(now_ms);
    let calc = compute(&mut c, entry_id, Some(end)).await?;
    let phases: Vec<String> = sqlx::query_scalar("SELECT phase FROM photos WHERE entry_id = $1").bind(entry_id).fetch_all(&mut *c).await?;
    Ok(json!({
        "started_at": e.started_at, "ended_at": end, "break_minutes": calc.break_minutes,
        "reported_minutes": calc.minutes, "reported_hours": minutes_to_hours(calc.minutes),
        "photos": phases.len(), "has_before": phases.iter().any(|p| p == "before"), "has_after": phases.iter().any(|p| p == "after"),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishReq {
    pub result: Option<String>,
    pub note_done: Option<String>,
    pub note_pending: Option<String>,
    pub user_ended_at: Option<i64>,
    pub client_key: Option<String>,
    pub after_photo: Option<String>,
}

pub struct Finished {
    pub duplicate: bool,
    pub break_minutes: i64,
}

/// จบงาน + ส่งตรวจ (ขั้นตอนเดียวหลังผู้ใช้ตรวจสรุป) — แนบรูปหลังทำงานมาพร้อมกันได้
pub async fn finish_entry(st: &AppState, actor: &Actor, entry_id: i64, r: FinishReq) -> AppResult<Finished> {
    let client_key = r.client_key.filter(|k| !k.is_empty());
    let mut tx = st.db.begin().await?;
    lock_employee(&mut tx, actor.id).await?;
    let e = own_entry(&mut tx, actor, entry_id).await?;
    if e.status == "pending" && client_key.is_some() && e.client_key == client_key {
        return Ok(Finished { duplicate: true, break_minutes: compute(&mut tx, entry_id, None).await?.break_minutes });
    }
    if e.status != "working" && e.status != "returned" {
        return Err(AppError::bad(format!("สถานะ \"{}\" จบงานไม่ได้", e.status)));
    }
    let result = r.result.as_deref().filter(|x| ["done", "partial", "blocked"].contains(x)).ok_or_else(|| AppError::bad("ต้องระบุผลการทำงาน"))?;
    if let Some(data_url) = r.after_photo.as_deref().filter(|s| !s.is_empty()) {
        let photo = decode_data_url(data_url)?;
        let ck = client_key.as_ref().map(|k| format!("{k}:after"));
        let dup: Option<i64> = sqlx::query_scalar("SELECT id FROM photos WHERE client_key = $1").bind(&ck).fetch_optional(&mut *tx).await?;
        if dup.is_none() {
            insert_photo(st, &mut tx, &e, &photo, PhotoMeta { phase: "after", source: "liff", line_message_id: None, client_key: ck }).await?;
        }
    }
    let phases: Vec<String> = sqlx::query_scalar("SELECT phase FROM photos WHERE entry_id = $1").bind(entry_id).fetch_all(&mut *tx).await?;
    if !phases.iter().any(|p| p == "before") {
        return Err(AppError::bad("ต้องมีรูปก่อนทำงานอย่างน้อย 1 รูป"));
    }
    if !phases.iter().any(|p| p == "after") {
        return Err(AppError::bad("ต้องมีรูปหลังทำงานอย่างน้อย 1 รูป"));
    }
    let t = now_ms();
    let end = e.ended_at.unwrap_or(t);
    if end <= e.started_at {
        return Err(AppError::bad("เวลาจบต้องหลังเวลาเริ่ม"));
    }
    let existing = intervals(&mut tx, actor.id, Some(e.id)).await?;
    if find_overlap(&Interval { id: Some(e.id), started_at: e.started_at, ended_at: Some(end) }, &existing).is_some() {
        return Err(AppError::conflict("ช่วงเวลาทับซ้อนกับรายการเดิม"));
    }
    let mut reasons: Vec<&str> = Vec::new();
    if r.user_ended_at.is_some_and(|u| (u - end).abs() > 60_000) {
        reasons.push("ผู้ใช้แจ้งเวลาจบต่างจากเวลาที่ระบบรับข้อมูล");
    }
    if end - e.started_at > 12 * HOUR_MS {
        reasons.push("ช่วงเวลายาวผิดปกติ (>12 ชม.)");
    }
    let reason = (!reasons.is_empty()).then(|| reasons.join("; "));
    let clean = |s: Option<String>| s.map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
    sqlx::query(
        "UPDATE ot_entries SET ended_at = $1, user_ended_at = $2, result = $3, note_done = $4, note_pending = $5, status = 'pending', submitted_at = $6,
                needs_review = $7, review_reason = $8, updated_at = $6, client_key = COALESCE($9, client_key) WHERE id = $10",
    )
    .bind(end).bind(r.user_ended_at).bind(result).bind(clean(r.note_done)).bind(clean(r.note_pending)).bind(t)
    .bind(reason.is_some()).bind(&reason).bind(&client_key).bind(entry_id)
    .execute(&mut *tx).await?;
    let calc = compute(&mut tx, entry_id, None).await?;
    sqlx::query("UPDATE ot_entries SET reported_minutes = $1 WHERE id = $2").bind(calc.minutes as i32).bind(entry_id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO approvals(entry_id, actor_id, action, from_status, to_status, created_at) VALUES ($1, $2, 'submit', $3, 'pending', $4)")
        .bind(entry_id).bind(actor.id).bind(&e.status).bind(t).execute(&mut *tx).await?;
    audit(&mut tx, Some(actor.id), "ot.submit", &e.entry_no, json!({ "result": result })).await?;
    tx.commit().await?;
    Ok(Finished { duplicate: false, break_minutes: calc.break_minutes })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeFixReq {
    pub user_started_at: Option<i64>,
    pub user_ended_at: Option<i64>,
    pub reason: Option<String>,
}
/// พนักงานขอแก้เวลาย้อนหลัง — เก็บเป็น user_* แยกจากเวลาระบบ และติดธงให้หัวหน้าตรวจ (ไม่แก้เวลาระบบเอง)
pub async fn request_time_fix(st: &AppState, actor: &Actor, entry_id: i64, r: TimeFixReq) -> AppResult<()> {
    let mut tx = st.db.begin().await?;
    let e = own_entry(&mut tx, actor, entry_id).await?;
    if e.locked {
        return Err(AppError::bad("รายการถูกล็อกแล้ว"));
    }
    let reason = r.reason.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).ok_or_else(|| AppError::bad("ต้องระบุเหตุผล"))?;
    let t = now_ms();
    sqlx::query("UPDATE ot_entries SET user_started_at = $1, user_ended_at = $2, needs_review = TRUE, review_reason = $3, updated_at = $4 WHERE id = $5")
        .bind(r.user_started_at).bind(r.user_ended_at).bind(format!("ขอแก้เวลาย้อนหลัง: {reason}")).bind(t).bind(entry_id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO approvals(entry_id, actor_id, action, from_status, to_status, reason, created_at) VALUES ($1, $2, 'time_fix_request', $3, $3, $4, $5)")
        .bind(entry_id).bind(actor.id).bind(&e.status).bind(&reason).bind(t).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// id ของงานที่กำลังทำอยู่ของพนักงาน (มีได้ทีละรายการ)
pub async fn current_entry(db: &PgPool, employee_id: i64) -> AppResult<Option<(i64, String)>> {
    Ok(sqlx::query_as("SELECT id, entry_no FROM ot_entries WHERE employee_id = $1 AND status = 'working'").bind(employee_id).fetch_optional(db).await?)
}
