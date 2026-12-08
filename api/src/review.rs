//! การตรวจรับรองของหัวหน้า/ผู้ดูแล: อนุมัติ ส่งกลับ ไม่อนุมัติ ปรับชั่วโมง ปลดล็อก ตั้งเวลาใหม่ และติดธงลืมจบงาน
//! (ย้ายจาก decide / setTimes / flagForgotten ใน server/ot.js ของระบบเดิม)
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;

use crate::{
    auth::{supervisor_departments, Actor},
    error::{AppError, AppResult},
    ot::{compute, fetch_entry, intervals, lock_employee, Entry},
    otcalc::{find_overlap, is_forgot_to_end, local_date, Interval, Status},
    state::{audit, now_ms, AppState},
};

/// หัวหน้าตรวจเฉพาะคำขอของแผนกที่ดูแล; HR รับรองเฉพาะขั้นสุดท้าย; admin ใช้แก้เวลา/ปลดล็อกได้
async fn check_reviewer(st: &AppState, actor: &Actor, e: &Entry, deny: &str) -> AppResult<()> {
    if actor.role == "admin" {
        return Ok(());
    }
    if actor.role == "supervisor" {
        let department: Option<String> = sqlx::query_scalar("SELECT department FROM employees WHERE id = $1")
            .bind(e.employee_id).fetch_optional(&st.db).await?.flatten();
        let managed = supervisor_departments(st, actor).await?;
        if e.status != "pending" || !department.is_some_and(|d| managed.contains(&d)) {
            return Err(AppError::forbidden("หัวหน้าตรวจได้เฉพาะคำขอรอตรวจของแผนกที่รับผิดชอบ"));
        }
        return Ok(());
    }
    if actor.role == "hr" {
        if !["pending_hr", "approved"].contains(&e.status.as_str()) {
            return Err(AppError::forbidden("HR ตรวจได้เฉพาะคำขอที่ส่งต่อจากหัวหน้า หรือรายการที่อนุมัติแล้ว"));
        }
        return Ok(());
    }
    Err(AppError::forbidden(deny))
}
fn reason_of(r: &Option<String>) -> Option<String> {
    r.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecideReq {
    pub action: Option<String>,
    pub reason: Option<String>,
    pub approved_minutes: Option<i64>,
}

/// approve | adjust (ปรับชั่วโมงแล้วอนุมัติ) | return | reject | reopen (ปลดล็อกเพื่อแก้ ต้องตรวจใหม่ — เฉพาะผู้ดูแล)
pub async fn decide(st: &AppState, actor: &Actor, entry_id: i64, r: DecideReq) -> AppResult<()> {
    let mut tx = st.db.begin().await?;
    // ล็อกแถวไว้: หัวหน้าสองคนกดพร้อมกันจะไม่ตัดสินซ้อนกัน
    sqlx::query("SELECT id FROM ot_entries WHERE id = $1 FOR UPDATE").bind(entry_id).execute(&mut *tx).await?;
    let e = fetch_entry(&mut tx, entry_id).await?.ok_or_else(|| AppError::not_found("ไม่พบรายการ"))?;
    check_reviewer(st, actor, &e, "ไม่มีสิทธิ์ตรวจรับรอง").await?;
    if e.employee_id == actor.id {
        return Err(AppError::forbidden("ห้ามอนุมัติ OT ของตนเอง"));
    }
    let action = r.action.as_deref().unwrap_or("");
    let reason = reason_of(&r.reason);
    let t = now_ms();
    let log = |to: &'static str, old: Option<i32>, new: Option<i32>| {
        sqlx::query("INSERT INTO approvals(entry_id, actor_id, action, from_status, to_status, reason, old_minutes, new_minutes, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
            .bind(entry_id).bind(actor.id).bind(action.to_string()).bind(e.status.clone()).bind(to).bind(reason.clone()).bind(old).bind(new).bind(t)
    };
    match action {
        "reopen" => {
            if !actor.has_role("admin") {
                return Err(AppError::forbidden("เฉพาะผู้ดูแลระบบปลดล็อกได้"));
            }
            if reason.is_none() {
                return Err(AppError::bad("ต้องระบุเหตุผล"));
            }
            sqlx::query("UPDATE ot_entries SET status = 'returned', locked = FALSE, approved_minutes = NULL, decided_at = NULL, decided_by = NULL, supervisor_approved_by = NULL, supervisor_approved_at = NULL, hr_approved_by = NULL, hr_approved_at = NULL, updated_at = $1 WHERE id = $2").bind(t).bind(entry_id).execute(&mut *tx).await?;
            log("returned", e.approved_minutes, None).execute(&mut *tx).await?;
        }
        "approve" | "adjust" | "return" | "reject" => {
            let stage_status = if actor.role == "supervisor" { "pending" } else if actor.role == "hr" { "pending_hr" } else { "" };
            if e.status != stage_status {
                return Err(AppError::bad("รายการนี้ไม่อยู่ในขั้นอนุมัติของคุณ"));
            }
            if action == "approve" || action == "adjust" {
                let minutes = if action == "adjust" {
                    let m = r.approved_minutes.filter(|m| (0..=24 * 60).contains(m)).ok_or_else(|| AppError::bad("นาทีที่รับรองไม่ถูกต้อง"))?;
                    if reason.is_none() {
                        return Err(AppError::bad("ปรับชั่วโมงต้องระบุเหตุผล"));
                    }
                    Some(m as i32)
                } else {
                    e.reported_minutes
                };
                if actor.role == "supervisor" {
                    sqlx::query("UPDATE ot_entries SET status = 'pending_hr', approved_minutes = $1, supervisor_approved_by = $2, supervisor_approved_at = $3, needs_review = FALSE, updated_at = $3 WHERE id = $4")
                        .bind(minutes).bind(actor.id).bind(t).bind(entry_id).execute(&mut *tx).await?;
                    log("pending_hr", e.reported_minutes, minutes).execute(&mut *tx).await?;
                } else {
                    sqlx::query("UPDATE ot_entries SET status = 'approved', approved_minutes = $1, locked = TRUE, hr_approved_by = $2, hr_approved_at = $3, decided_at = $3, decided_by = $2, needs_review = FALSE, updated_at = $3 WHERE id = $4")
                        .bind(minutes).bind(actor.id).bind(t).bind(entry_id).execute(&mut *tx).await?;
                    log("approved", e.approved_minutes.or(e.reported_minutes), minutes).execute(&mut *tx).await?;
                }
            } else {
                if reason.is_none() {
                    return Err(AppError::bad("ต้องระบุเหตุผล"));
                }
                let to = if action == "return" { "returned" } else { "rejected" };
                sqlx::query("UPDATE ot_entries SET status = $1, locked = $2, decided_at = $3, decided_by = $4, updated_at = $3 WHERE id = $5")
                    .bind(to).bind(to == "rejected").bind(t).bind(actor.id).bind(entry_id).execute(&mut *tx).await?;
                log(to, None, None).execute(&mut *tx).await?;
            }
        }
        _ => return Err(AppError::bad("การกระทำไม่ถูกต้อง")),
    }
    audit(&mut tx, Some(actor.id), &format!("ot.{action}"), &e.entry_no, json!({ "reason": reason, "approvedMinutes": r.approved_minutes })).await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetTimesReq {
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub reason: Option<String>,
}

/// หัวหน้า/ผู้ดูแลตั้งเวลาระบบใหม่ตามที่ตรวจสอบแล้ว — เก็บค่าเดิมไว้ในประวัติ แล้วคำนวณนาทีใหม่
pub async fn set_times(st: &AppState, actor: &Actor, entry_id: i64, r: SetTimesReq) -> AppResult<()> {
    let mut tx = st.db.begin().await?;
    let e = fetch_entry(&mut tx, entry_id).await?.ok_or_else(|| AppError::not_found("ไม่พบรายการ"))?;
    lock_employee(&mut tx, e.employee_id).await?;
    check_reviewer(st, actor, &e, "ไม่มีสิทธิ์").await?;
    if e.locked {
        return Err(AppError::bad("รายการถูกล็อกแล้ว ต้องปลดล็อกก่อน"));
    }
    let reason = reason_of(&r.reason).ok_or_else(|| AppError::bad("ต้องระบุเหตุผล"))?;
    let start = r.started_at.filter(|v| *v > 0).unwrap_or(e.started_at);
    let end = r.ended_at.filter(|v| *v > 0).or(e.ended_at);
    if end.is_some_and(|en| en <= start) {
        return Err(AppError::bad("เวลาจบต้องหลังเวลาเริ่ม"));
    }
    let existing = intervals(&mut tx, e.employee_id, Some(e.id)).await?;
    if find_overlap(&Interval { id: Some(e.id), started_at: start, ended_at: end }, &existing).is_some() {
        return Err(AppError::conflict("ช่วงเวลาทับซ้อนกับรายการเดิม"));
    }
    let t = now_ms();
    sqlx::query("UPDATE ot_entries SET started_at = $1, ended_at = $2, work_date = $3, needs_review = FALSE, review_reason = NULL, updated_at = $4 WHERE id = $5")
        .bind(start).bind(end).bind(local_date(start)).bind(t).bind(entry_id).execute(&mut *tx).await?;
    let fmt = |v: Option<i64>| v.map(|x| x.to_string()).unwrap_or_else(|| "-".into());
    let detail = format!("{reason} (เดิม {}–{} ใหม่ {start}–{})", e.started_at, fmt(e.ended_at), fmt(end));
    sqlx::query("INSERT INTO approvals(entry_id, actor_id, action, from_status, to_status, reason, old_minutes, new_minutes, created_at) VALUES ($1, $2, 'set_times', $3, $3, $4, $5, NULL, $6)")
        .bind(entry_id).bind(actor.id).bind(&e.status).bind(detail).bind(e.reported_minutes).bind(t).execute(&mut *tx).await?;
    if end.is_some() {
        let calc = compute(&mut tx, entry_id, None).await?;
        sqlx::query("UPDATE ot_entries SET reported_minutes = $1 WHERE id = $2").bind(calc.minutes as i32).bind(entry_id).execute(&mut *tx).await?;
    }
    audit(&mut tx, Some(actor.id), "ot.set_times", &e.entry_no, json!({ "reason": reason })).await?;
    tx.commit().await?;
    Ok(())
}

/// ติดธง "ลืมจบงาน" ให้รายการที่ยังทำอยู่และเลยเวลาเลิกตามแผน + ช่วงผ่อนผัน 3 ชม. — ไม่เติมเวลาเลิกให้เอง
pub async fn flag_forgotten(db: &PgPool, now: i64) -> AppResult<u64> {
    let rows: Vec<(i64, i64, Option<String>, String)> = sqlx::query_as(
        "SELECT e.id, e.started_at, e.planned_end, p.planned_end_options FROM ot_entries e JOIN projects p ON p.id = e.project_id WHERE e.status = 'working' AND NOT e.needs_review",
    ).fetch_all(db).await?;
    let mut n = 0;
    for (id, started_at, planned_end, options) in rows {
        let planned = planned_end.filter(|p| !p.is_empty()).or_else(|| options.split(',').next_back().map(|s| s.trim().to_string()));
        // เวลาแผนที่อ่านไม่ออก → ใช้กฎ 8 ชม. + ผ่อนผัน แทนการข้ามรายการ
        let forgot = is_forgot_to_end(started_at, None, Status::Working, planned.as_deref(), now, 180)
            .or_else(|_| is_forgot_to_end(started_at, None, Status::Working, None, now, 180))?;
        if forgot {
            n += sqlx::query("UPDATE ot_entries SET needs_review = TRUE, review_reason = 'ลืมจบงาน: ยังไม่กดจบหลังเวลาเลิกตามแผน', updated_at = $1 WHERE id = $2 AND status = 'working'")
                .bind(now).bind(id).execute(db).await?.rows_affected();
        }
    }
    Ok(n)
}
