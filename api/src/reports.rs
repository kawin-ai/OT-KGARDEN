//! รายงาน/Dashboard: ดึงรายการตามตัวกรองครั้งเดียว แล้วรวมยอดทุกมุมมองจากชุดเดียวกัน (ยอดจึงตรงกันเสมอ)
//! (ย้ายจาก server/reports.js ของระบบเดิม)
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{PgPool, Postgres, QueryBuilder};

use crate::{
    error::{AppError, AppResult},
    i18n::fmt_time,
    otcalc::{civil_from_days, days_from_civil, group_totals, minutes_to_hours, summarize, EntryRow, GroupTotal, Status},
};

pub fn status_th(s: &str) -> &'static str {
    match s {
        "working" => "กำลังทำงาน",
        "pending" => "รอตรวจ",
        "pending_hr" => "รอ HR อนุมัติ",
        "approved" => "อนุมัติแล้ว",
        "returned" => "ส่งกลับแก้ไข",
        "rejected" => "ไม่อนุมัติ",
        _ => "",
    }
}
fn result_th(s: &str) -> &'static str {
    match s {
        "done" => "เสร็จแล้ว",
        "partial" => "ทำได้บางส่วน",
        "blocked" => "ติดปัญหา",
        _ => "",
    }
}

/// ตัวกรองจาก query string (ค่าว่าง = ไม่กรอง)
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterQuery {
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub factory_id: Option<String>,
    pub branch: Option<String>,
    pub department: Option<String>,
    pub employee_id: Option<String>,
    pub project_id: Option<String>,
    pub job_id: Option<String>,
    pub status: Option<String>,
    pub needs_review: Option<String>,
    pub include_demo: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub struct Filters {
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub factory_id: Option<i64>,
    pub factory_ids: Option<Vec<i64>>,
    pub departments: Option<Vec<String>>,
    pub branch: Option<String>,
    pub department: Option<String>,
    pub employee_id: Option<i64>,
    pub project_id: Option<i64>,
    pub job_id: Option<i64>,
    pub status: Option<String>,
    pub needs_review: bool,
    pub include_demo: bool,
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

impl FilterQuery {
    pub fn into_filters(self) -> AppResult<Filters> {
        let text = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let id = |v: Option<String>, name: &str| -> AppResult<Option<i64>> {
            match text(v) {
                None => Ok(None),
                Some(s) => s.parse::<i64>().map(Some).map_err(|_| AppError::bad(format!("{name} ไม่ถูกต้อง"))),
            }
        };
        let date = |v: Option<String>| -> AppResult<Option<String>> {
            match text(v) {
                Some(s) if !is_iso_date(&s) => Err(AppError::bad("วันที่ต้องเป็นรูปแบบ ปปปป-ดด-วว")),
                other => Ok(other),
            }
        };
        let status = text(self.status);
        if status.as_deref().is_some_and(|s| Status::parse(s).is_none()) {
            return Err(AppError::bad("สถานะไม่ถูกต้อง"));
        }
        Ok(Filters {
            date_from: date(self.date_from)?,
            date_to: date(self.date_to)?,
            factory_id: id(self.factory_id, "โรงงาน")?,
            factory_ids: None,
            departments: None,
            branch: text(self.branch),
            department: text(self.department),
            employee_id: id(self.employee_id, "พนักงาน")?,
            project_id: id(self.project_id, "โครงการ")?,
            job_id: id(self.job_id, "JOB")?,
            status,
            needs_review: self.needs_review.as_deref() == Some("1"),
            include_demo: self.include_demo.as_deref() != Some("0"),
        })
    }
}

/// "YYYY-MM-DD" → "7 ธ.ค. 2569"
pub fn th_date(iso: &str) -> String {
    const MONTHS: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];
    let p: Vec<i64> = iso.split('-').filter_map(|x| x.parse().ok()).collect();
    match p[..] {
        [y, m, d] if (1..=12).contains(&m) => format!("{d} {} {}", MONTHS[(m - 1) as usize], y + 543),
        _ => "-".into(),
    }
}

/// "YYYY-MM-DD" → สัปดาห์ ISO "2026-W50" (สัปดาห์เริ่มวันจันทร์ ปีของสัปดาห์ = ปีของวันพฤหัสบดี)
pub fn iso_week(iso: &str) -> Option<String> {
    let p: Vec<i64> = iso.split('-').filter_map(|x| x.parse().ok()).collect();
    let [y, m, d] = p[..] else { return None };
    let days = days_from_civil(y, m, d);
    let weekday = (days + 3).rem_euclid(7); // จันทร์ = 0 (1970-01-01 เป็นวันพฤหัสบดี)
    let thursday = days - weekday + 3;
    let (wy, _, _) = civil_from_days(thursday);
    Some(format!("{wy}-W{:02}", (thursday - days_from_civil(wy, 1, 1)) / 7 + 1))
}

fn issues_of(r: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let status = r["status"].as_str().unwrap_or("");
    if r["needs_review"].as_bool() == Some(true) {
        out.push(r["review_reason"].as_str().filter(|s| !s.is_empty()).unwrap_or("ต้องตรวจสอบ").to_string());
    }
    if status == "working" && r["ended_at"].is_null() {
        out.push("ยังไม่จบงาน".into());
    }
    if status != "working" && (r["n_before"].as_i64().unwrap_or(0) == 0 || r["n_after"].as_i64().unwrap_or(0) == 0) {
        out.push("รูปไม่ครบ".into());
    }
    if status == "returned" {
        out.push("ถูกส่งกลับแก้ไข".into());
    }
    out
}

/// รายการ OT ตามตัวกรอง พร้อมชื่อ/ชั่วโมง/ข้อความเวลา/ปัญหาที่ต้องดู — ใหม่สุดก่อน
pub async fn filtered_entries(db: &PgPool, f: &Filters) -> AppResult<Vec<Value>> {
    entries_with_evidence(db, f, false).await
}

pub async fn entries_with_evidence(db: &PgPool, f: &Filters, photos: bool) -> AppResult<Vec<Value>> {
    let mut qb = QueryBuilder::<Postgres>::new(
        "SELECT to_jsonb(t) FROM (SELECT e.*, j.seq_no AS job_seq, j.name AS job_name, f.name AS factory_name, f.code AS factory_code, p.name AS project_name,
           emp.emp_code, emp.first_th, emp.last_th, emp.nickname, emp.department, emp.branch, emp.is_demo,
           sup.first_th AS supervisor_approver_name, sup.emp_code AS supervisor_approver_code,
           hr.first_th AS hr_approver_name, hr.emp_code AS hr_approver_code,
           (SELECT COUNT(*) FROM photos ph WHERE ph.entry_id = e.id AND ph.phase = 'before') AS n_before,
           (SELECT COUNT(*) FROM photos ph WHERE ph.entry_id = e.id AND ph.phase = 'after') AS n_after",
    );
    if photos {
        qb.push(", emp.position, COALESCE((SELECT jsonb_agg(jsonb_build_object('id', ph.id, 'phase', ph.phase) ORDER BY ph.uploaded_at, ph.id)
                 FROM photos ph WHERE ph.entry_id = e.id), '[]'::jsonb) AS photos");
    }
    qb.push(" FROM ot_entries e JOIN jobs j ON j.id = e.job_id JOIN factories f ON f.id = e.factory_id JOIN projects p ON p.id = e.project_id JOIN employees emp ON emp.id = e.employee_id
         LEFT JOIN employees sup ON sup.id = e.supervisor_approved_by LEFT JOIN employees hr ON hr.id = e.hr_approved_by
         WHERE TRUE",
    );
    if let Some(v) = &f.date_from {
        qb.push(" AND e.work_date >= ").push_bind(v.clone());
    }
    if let Some(v) = &f.date_to {
        qb.push(" AND e.work_date <= ").push_bind(v.clone());
    }
    if let Some(v) = f.factory_id {
        qb.push(" AND e.factory_id = ").push_bind(v);
    }
    if let Some(v) = &f.factory_ids {
        qb.push(" AND e.factory_id = ANY(").push_bind(v.clone()).push(")");
    }
    if let Some(v) = &f.departments {
        qb.push(" AND emp.department = ANY(").push_bind(v.clone()).push(")");
    }
    if let Some(v) = &f.branch {
        qb.push(" AND emp.branch = ").push_bind(v.clone());
    }
    if let Some(v) = &f.department {
        qb.push(" AND emp.department = ").push_bind(v.clone());
    }
    if let Some(v) = f.employee_id {
        qb.push(" AND e.employee_id = ").push_bind(v);
    }
    if let Some(v) = f.project_id {
        qb.push(" AND e.project_id = ").push_bind(v);
    }
    if let Some(v) = f.job_id {
        qb.push(" AND e.job_id = ").push_bind(v);
    }
    if let Some(v) = &f.status {
        qb.push(" AND e.status = ").push_bind(v.clone());
    }
    if f.needs_review {
        qb.push(" AND (e.needs_review OR e.status = 'returned')");
    }
    if !f.include_demo {
        qb.push(" AND NOT emp.is_demo");
    }
    qb.push(" ORDER BY e.work_date DESC, e.started_at DESC, e.id DESC) t");
    let rows: Vec<Value> = qb.build_query_scalar().fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|mut r| {
            let name = format!("{} {}", r["first_th"].as_str().unwrap_or(""), r["last_th"].as_str().unwrap_or("")).trim().to_string();
            let hours = |v: &Value| v.as_i64().map(minutes_to_hours);
            let extra = json!({
                "status_th": status_th(r["status"].as_str().unwrap_or("")),
                "result_th": result_th(r["result"].as_str().unwrap_or("")),
                "employee_name": name,
                "hours_reported": hours(&r["reported_minutes"]),
                "hours_approved": hours(&r["approved_minutes"]),
                "start_txt": fmt_time("th", r["started_at"].as_i64()),
                "end_txt": fmt_time("th", r["ended_at"].as_i64()),
                "issues": issues_of(&r),
            });
            if let (Some(obj), Value::Object(ex)) = (r.as_object_mut(), extra) {
                obj.extend(ex);
            }
            r
        })
        .collect())
}

fn calc_row(r: &Value) -> Option<EntryRow> {
    Some(EntryRow {
        status: Status::parse(r["status"].as_str()?)?,
        reported_minutes: r["reported_minutes"].as_i64(),
        approved_minutes: r["approved_minutes"].as_i64(),
        employee_id: r["employee_id"].as_i64()?,
        factory_id: r["factory_id"].as_i64(),
        job_id: r["job_id"].as_i64(),
        date: r["work_date"].as_str()?.to_string(),
        needs_review: r["needs_review"].as_bool().unwrap_or(false),
    })
}
fn total_json<K>(g: &GroupTotal<K>, key: Value) -> Map<String, Value> {
    let v = json!({ "key": key, "approvedMinutes": g.approved_minutes, "pendingMinutes": g.pending_minutes, "approvedHours": g.approved_hours, "pendingHours": g.pending_hours,
        "employees": g.employees, "days": g.days, "count": g.count });
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}
fn with(mut m: Map<String, Value>, extra: Value) -> Value {
    if let Value::Object(ex) = extra {
        m.extend(ex);
    }
    Value::Object(m)
}
/// ค่าที่ไม่ซ้ำ ตามลำดับที่พบ
fn distinct(items: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    items.filter(|s| seen.insert(s.clone())).collect()
}

pub async fn dashboard(db: &PgPool, f: &Filters) -> AppResult<Value> {
    let entries = filtered_entries(db, f).await?;
    let rows: Vec<EntryRow> = entries.iter().filter_map(calc_row).collect();
    let s = summarize(&rows);
    let first = |pred: &dyn Fn(&Value) -> bool| entries.iter().find(|e| pred(e));

    let by_factory: Vec<Value> = group_totals(&rows, |e| e.factory_id).iter().map(|g| {
        let e = first(&|x| x["factory_id"].as_i64() == Some(g.key));
        with(total_json(g, json!(g.key)), json!({ "name": e.map(|e| e["factory_name"].clone()) }))
    }).collect();
    let by_job: Vec<Value> = group_totals(&rows, |e| Some((e.factory_id?, e.job_id?))).iter().map(|g| {
        let (fid, jid) = g.key;
        let e = first(&|x| x["factory_id"].as_i64() == Some(fid) && x["job_id"].as_i64() == Some(jid));
        let col = |k: &str| e.map(|e| e[k].clone());
        with(total_json(g, json!(format!("{fid}:{jid}"))), json!({ "factory_id": fid, "factory_name": col("factory_name"), "job_id": jid, "job_seq": col("job_seq"), "job_name": col("job_name") }))
    }).collect();
    let by_employee: Vec<Value> = group_totals(&rows, |e| Some(e.employee_id)).iter().map(|g| {
        let mine: Vec<&Value> = entries.iter().filter(|x| x["employee_id"].as_i64() == Some(g.key)).collect();
        let col = |k: &str| mine.first().map(|e| e[k].clone());
        with(total_json(g, json!(g.key)), json!({
            "emp_code": col("emp_code"), "name": col("employee_name"), "nickname": col("nickname"), "department": col("department"), "branch": col("branch"), "is_demo": col("is_demo"),
            "factories": distinct(mine.iter().filter_map(|x| x["factory_name"].as_str().map(str::to_string))),
            "jobs": distinct(mine.iter().map(|x| format!("JOB {} {}", x["job_seq"], x["job_name"].as_str().unwrap_or("")))),
        }))
    }).collect();
    let sorted = |mut v: Vec<GroupTotal<String>>| {
        v.sort_by(|a, b| a.key.cmp(&b.key));
        v.iter().map(|g| Value::Object(total_json(g, json!(g.key)))).collect::<Vec<Value>>()
    };
    let by_date = sorted(group_totals(&rows, |e| Some(e.date.clone())));
    let by_week = sorted(group_totals(&rows, |e| iso_week(&e.date)));
    let by_month = sorted(group_totals(&rows, |e| e.date.get(..7).map(str::to_string)));

    // ตาราง พนักงาน × วันที่ (นาทีอนุมัติ + รอตรวจ)
    let dates: BTreeSet<&str> = entries.iter().filter_map(|e| e["work_date"].as_str()).collect();
    struct MatrixRow { emp_code: Value, name: Value, cells: BTreeMap<String, (i64, i64)>, approved: i64, pending: i64 }
    let mut order: Vec<i64> = Vec::new();
    let mut matrix: BTreeMap<i64, MatrixRow> = BTreeMap::new();
    for e in &entries {
        let (Some(emp), Some(status), Some(date)) = (e["employee_id"].as_i64(), e["status"].as_str(), e["work_date"].as_str()) else { continue };
        if status != "approved" && status != "pending" && status != "pending_hr" {
            continue;
        }
        let row = matrix.entry(emp).or_insert_with(|| {
            order.push(emp);
            MatrixRow { emp_code: e["emp_code"].clone(), name: e["employee_name"].clone(), cells: BTreeMap::new(), approved: 0, pending: 0 }
        });
        let cell = row.cells.entry(date.to_string()).or_insert((0, 0));
        if status == "approved" {
            let m = e["approved_minutes"].as_i64().unwrap_or(0);
            cell.0 += m;
            row.approved += m;
        } else {
            let m = e["reported_minutes"].as_i64().unwrap_or(0);
            cell.1 += m;
            row.pending += m;
        }
    }
    let matrix_rows: Vec<Value> = order.iter().filter_map(|id| matrix.get(id)).map(|r| {
        let cells: Map<String, Value> = r.cells.iter().map(|(d, (a, p))| (d.clone(), json!({ "approved": a, "pending": p }))).collect();
        json!({ "emp_code": r.emp_code, "name": r.name, "cells": cells, "approved": r.approved, "pending": r.pending })
    }).collect();
    let issues: Vec<&Value> = entries.iter().filter(|e| e["issues"].as_array().is_some_and(|a| !a.is_empty())).collect();

    Ok(json!({
        "summary": { "approvedMinutes": s.approved_minutes, "pendingMinutes": s.pending_minutes, "approvedHours": s.approved_hours, "pendingHours": s.pending_hours,
            "employees": s.employees, "pendingCount": s.pending_count, "issueCount": s.issue_count, "entries": s.entries },
        "byFactory": by_factory, "byJob": by_job, "byEmployee": by_employee, "byDate": by_date, "byWeek": by_week, "byMonth": by_month,
        "matrixEmployeeDate": { "dates": dates, "rows": matrix_rows },
        "issues": issues, "entries": entries,
    }))
}

/// ช่อง CSV: กันสูตร Excel ด้วย ' นำหน้า และครอบเครื่องหมายคำพูดเมื่อจำเป็น
fn csv_cell(v: &str) -> String {
    let mut s = v.to_string();
    if s.starts_with(['=', '+', '-', '@']) {
        s.insert(0, '\'');
    }
    if s.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// CSV (UTF-8 มี BOM ให้ Excel ไทยอ่านได้) พร้อมบรรทัดหัวระบุช่วงวันที่และสถานะที่ใช้คำนวณ
pub async fn entries_csv(db: &PgPool, f: &Filters) -> AppResult<String> {
    let rows = filtered_entries(db, f).await?;
    const HEAD: [&str; 18] = ["เลขที่", "วันที่", "รหัสพนักงาน", "ชื่อ", "แผนก", "สาขาต้นสังกัด", "โรงงานที่ทำงาน", "โครงการ", "JOB", "เริ่ม", "จบ", "นาทีที่รายงาน", "ชม.ที่รายงาน", "นาทีอนุมัติ", "ชม.อนุมัติ", "สถานะ", "ผล", "ต้องตรวจสอบ"];
    let line = |cells: Vec<String>| cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(",");
    let mut lines = vec![
        csv_cell(&format!(
            "# ช่วงวันที่ {} ถึง {} | สถานะที่กรอง: {} | ยอด OT หลัก = ชั่วโมงอนุมัติแล้วเท่านั้น | หน่วย: คน-ชั่วโมง",
            f.date_from.as_deref().unwrap_or("-"), f.date_to.as_deref().unwrap_or("-"), f.status.as_deref().map(status_th).unwrap_or("ทุกสถานะ"),
        )),
        line(HEAD.iter().map(|h| h.to_string()).collect()),
    ];
    for r in &rows {
        let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
        let n = |k: &str| r[k].as_i64().map(|v| v.to_string()).unwrap_or_default();
        let issues = r["issues"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("; ")).unwrap_or_default();
        lines.push(line(vec![
            s("entry_no"), th_date(&s("work_date")), s("emp_code"), s("employee_name"), s("department"), s("branch"), s("factory_name"), s("project_name"),
            format!("JOB {} {}", r["job_seq"], s("job_name")), s("start_txt"), s("end_txt"), n("reported_minutes"), s("hours_reported"), n("approved_minutes"), s("hours_approved"),
            s("status_th"), s("result_th"), issues,
        ]));
    }
    Ok(format!("\u{feff}{}", lines.join("\r\n")))
}

/// ตัวเลือกของตัวกรองในหน้า dashboard
pub async fn options(db: &PgPool) -> AppResult<Value> {
    let list = |sql: &'static str| async move { sqlx::query_scalar::<_, Value>(sql).fetch_all(db).await };
    let texts = |sql: &'static str| async move { sqlx::query_scalar::<_, String>(sql).fetch_all(db).await };
    Ok(json!({
        "factories": list("SELECT to_jsonb(t) FROM (SELECT id, name FROM factories WHERE active ORDER BY id) t").await?,
        "branches": texts("SELECT DISTINCT branch FROM employees WHERE branch IS NOT NULL ORDER BY 1").await?,
        "departments": texts("SELECT DISTINCT department FROM employees WHERE department IS NOT NULL ORDER BY 1").await?,
        "employees": list("SELECT to_jsonb(t) FROM (SELECT id, emp_code, first_th, nickname, is_demo FROM employees WHERE active ORDER BY emp_code) t").await?,
        "projects": list("SELECT to_jsonb(t) FROM (SELECT id, name, factory_id FROM projects WHERE NOT is_template ORDER BY id) t").await?,
        "jobs": list("SELECT to_jsonb(t) FROM (SELECT j.id, j.seq_no, j.name, j.project_id FROM jobs j JOIN projects p ON p.id = j.project_id WHERE NOT p.is_template ORDER BY p.id, j.seq_no) t").await?,
        "statuses": { "working": status_th("working"), "pending": status_th("pending"), "pending_hr": status_th("pending_hr"), "approved": status_th("approved"), "returned": status_th("returned"), "rejected": status_th("rejected") },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thai_date_and_iso_week() {
        assert_eq!(th_date("2026-12-07"), "7 ธ.ค. 2569");
        assert_eq!(th_date("bad"), "-");
        assert_eq!(iso_week("2026-12-07").as_deref(), Some("2026-W50"));
        assert_eq!(iso_week("2021-01-03").as_deref(), Some("2020-W53")); // ต้นปีที่ยังเป็นสัปดาห์ของปีก่อน
        assert_eq!(iso_week("2024-12-30").as_deref(), Some("2025-W01")); // ปลายปีที่เป็นสัปดาห์แรกของปีถัดไป
        assert_eq!(iso_week("2026-01-01").as_deref(), Some("2026-W01"));
    }

    #[test]
    fn csv_cells_are_safe_for_excel() {
        assert_eq!(csv_cell("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(csv_cell("-5"), "'-5");
        assert_eq!(csv_cell("a,b"), "\"a,b\"");
        assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_cell("ปกติ"), "ปกติ");
    }

    #[test]
    fn filters_reject_bad_values() {
        let q = |f: FilterQuery| f.into_filters();
        assert!(q(FilterQuery { date_from: Some("2026-12-01".into()), status: Some("pending".into()), factory_id: Some("".into()), ..Default::default() }).is_ok());
        assert!(q(FilterQuery { date_from: Some("1/12/2569".into()), ..Default::default() }).is_err());
        assert!(q(FilterQuery { status: Some("x' OR 1=1".into()), ..Default::default() }).is_err());
        assert!(q(FilterQuery { factory_id: Some("abc".into()), ..Default::default() }).is_err());
        let f = q(FilterQuery { include_demo: Some("0".into()), needs_review: Some("1".into()), ..Default::default() }).unwrap();
        assert!(!f.include_demo && f.needs_review);
    }
}
