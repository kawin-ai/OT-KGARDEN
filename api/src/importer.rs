//! นำเข้ารายชื่อพนักงานจาก Excel — ตรวจตัวอย่างก่อน (preview) แล้วค่อยยืนยัน (commit)
//! ใช้รหัสพนักงาน (ข้อความ) เป็นกุญแจ upsert; นำเข้าเฉพาะคอลัมน์ที่ระบบใช้ (ย้ายจาก server/importer.js)
use std::{collections::HashMap, io::Cursor};

use calamine::{Data, Reader, Xlsx};
use serde_json::{json, Map, Value};
use sqlx::PgPool;

use crate::{
    error::{AppError, AppResult},
    otcalc::civil_from_days,
    state::{audit, now_ms},
};

/// ฟิลด์ที่นำเข้า เรียงตามคอลัมน์ในตาราง employees
const FIELDS: [&str; 13] = ["branch", "emp_code", "first_th", "last_th", "first_en", "last_en", "nationality", "nickname", "department", "position", "start_date", "probation_end", "title_th"];
const EMP_CODE: usize = 1;
const FIRST_TH: usize = 2;
const START_DATE: usize = 10;
const PROBATION_END: usize = 11;

/// หัวคอลัมน์ในไฟล์ → ฟิลด์ (จับแบบ "มีคำนี้" เพื่อทนต่อช่องว่าง/วงเล็บ)
fn header_matches(field: usize, h: &str) -> bool {
    let then = |a: &str, b: &str| h.find(a).is_some_and(|i| h[i + a.len()..].contains(b));
    match FIELDS[field] {
        "title_th" => h.contains("คำนำหน้า"),
        "branch" => h.contains("สาขา"),
        "emp_code" => h.contains("รหัส"),
        "first_th" => then("ชื่อ", "ไทย"),
        "last_th" => then("นามสกุล", "ไทย"),
        "first_en" => h == "ชื่อ",
        "last_en" => h == "นามสกุล",
        "nationality" => h.contains("สัญชาติ"),
        "nickname" => h.contains("ชื่อเล่น"),
        "department" => h.contains("แผนก"),
        "position" => h.contains("ตำแหน่ง"),
        "start_date" => h.contains("วันเริ่มงาน"),
        "probation_end" => h.contains("สิ้นสุดทดลองงาน"),
        _ => false,
    }
}

/// เลขวันที่ของ Excel (นับจาก 1899-12-30) → "YYYY-MM-DD"
fn serial_to_iso(serial: f64) -> String {
    let (y, m, d) = civil_from_days(serial.floor() as i64 - 25_569);
    format!("{y:04}-{m:02}-{d:02}")
}
fn cell_text(c: &Data) -> Option<String> {
    let s = match c {
        Data::String(s) => s.clone(),
        Data::Int(i) => i.to_string(),
        // รหัสที่ Excel เก็บเป็นตัวเลข: 123.0 → "123" (เลขศูนย์นำหน้าหายไปตั้งแต่ในไฟล์แล้ว)
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => (*f as i64).to_string(),
        Data::Float(f) => f.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => serial_to_iso(dt.as_f64()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(_) | Data::Empty => return None,
    };
    // ช่องที่กรอกแค่ "." หรือ "-" = ไม่มีข้อมูล
    Some(s.trim().to_string()).filter(|s| !s.is_empty() && s != "." && s != "-")
}

/// "05/01/2563" (วว/ดด/พ.ศ.) หรือ "2020-01-05" → "2020-01-05"
pub fn parse_thai_date(v: &str) -> Option<String> {
    let s = v.trim();
    let b = s.as_bytes();
    if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && b[..10].iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return Some(s[..10].to_string());
    }
    let parts: Vec<&str> = s.split('/').collect();
    let [d, m, y] = parts[..] else { return None };
    if d.is_empty() || d.len() > 2 || m.is_empty() || m.len() > 2 || y.len() != 4 {
        return None;
    }
    let (d, m, mut y): (u32, u32, i32) = (d.parse().ok()?, m.parse().ok()?, y.parse().ok()?);
    if y > 2400 {
        y -= 543; // พ.ศ. → ค.ศ.
    }
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| format!("{y:04}-{m:02}-{d:02}"))
}

#[derive(Debug, Clone)]
pub struct Rec {
    pub row: usize,
    pub vals: [Option<String>; 13],
    pub problems: Vec<String>,
    pub action: &'static str,
    pub diff: Vec<&'static str>,
}
#[derive(Debug, Default)]
pub struct Parsed {
    pub header: Vec<String>,
    pub rows: Vec<Rec>,
    pub errors: Vec<String>,
}

pub fn parse_employee_sheet(bytes: &[u8]) -> AppResult<Parsed> {
    let unreadable = || AppError::bad("อ่านไฟล์ Excel ไม่ได้ (ต้องเป็นไฟล์ .xlsx)");
    let mut wb: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(|_| unreadable())?;
    let range = wb.worksheet_range_at(0).ok_or_else(unreadable)?.map_err(|_| unreadable())?;
    let mut rows = range.rows();
    let Some(head) = rows.next() else {
        return Ok(Parsed { errors: vec!["ไฟล์ว่าง".into()], ..Default::default() });
    };
    let header: Vec<String> = head.iter().map(|c| cell_text(c).unwrap_or_default()).collect();
    let map: [Option<usize>; 13] = std::array::from_fn(|f| header.iter().position(|h| header_matches(f, h)));
    let mut errors = Vec::new();
    if map[EMP_CODE].is_none() {
        errors.push("ไม่พบคอลัมน์ \"รหัสพนักงาน\"".to_string());
    }
    if map[FIRST_TH].is_none() {
        errors.push("ไม่พบคอลัมน์ \"ชื่อ (ภาษาไทย)\"".to_string());
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    // แถวข้อมูลแรกคือแถวที่ 2 ของแผ่นงาน (ถ้าแผ่นงานเริ่มที่แถวแรก)
    let first_row = range.start().map_or(0, |(r, _)| r as usize) + 2;
    for (idx, r) in rows.enumerate() {
        if r.iter().all(|c| cell_text(c).is_none() && !matches!(c, Data::String(s) if !s.trim().is_empty())) {
            continue;
        }
        let mut rec = Rec { row: first_row + idx, vals: std::array::from_fn(|f| map[f].and_then(|i| r.get(i)).and_then(cell_text)), problems: Vec::new(), action: "", diff: Vec::new() };
        match &rec.vals[EMP_CODE] {
            None => rec.problems.push("ไม่มีรหัสพนักงาน".into()),
            Some(c) if !c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') => rec.problems.push("รหัสพนักงานมีอักขระแปลก".into()),
            _ => {}
        }
        if rec.vals[FIRST_TH].is_none() {
            rec.problems.push("ไม่มีชื่อภาษาไทย".into());
        }
        for (f, label) in [(START_DATE, "วันเริ่มงาน"), (PROBATION_END, "วันสิ้นสุดทดลองงาน")] {
            if let Some(raw) = rec.vals[f].take() {
                rec.vals[f] = parse_thai_date(&raw);
                if rec.vals[f].is_none() {
                    rec.problems.push(format!("วันที่ไม่ถูกต้อง ({label}): {raw}"));
                }
            }
        }
        if let Some(code) = rec.vals[EMP_CODE].clone() {
            match seen.get(&code) {
                Some(prev) => rec.problems.push(format!("รหัสซ้ำกับแถว {prev}")),
                None => {
                    seen.insert(code, rec.row);
                }
            }
        }
        out.push(rec);
    }
    Ok(Parsed { header, rows: out, errors })
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Counts {
    pub total: usize,
    pub new: usize,
    pub changed: usize,
    pub same: usize,
    pub invalid: usize,
}
impl Counts {
    fn json(&self) -> Value {
        json!({ "total": self.total, "new": self.new, "changed": self.changed, "same": self.same, "invalid": self.invalid })
    }
}

/// เทียบกับฐานข้อมูล: เพิ่มใหม่ / อัปเดต / เหมือนเดิม / ข้าม (แถวที่มีปัญหา)
async fn classify(conn: &mut sqlx::PgConnection, bytes: &[u8]) -> AppResult<(Parsed, Counts)> {
    let mut parsed = parse_employee_sheet(bytes)?;
    let codes: Vec<String> = parsed.rows.iter().filter(|r| r.problems.is_empty()).filter_map(|r| r.vals[EMP_CODE].clone()).collect();
    let existing: Vec<Value> = sqlx::query_scalar("SELECT to_jsonb(e) FROM employees e WHERE emp_code = ANY($1)").bind(&codes).fetch_all(&mut *conn).await?;
    let by_code: HashMap<&str, &Value> = existing.iter().filter_map(|e| Some((e["emp_code"].as_str()?, e))).collect();
    let mut c = Counts { total: parsed.rows.len(), ..Default::default() };
    for r in &mut parsed.rows {
        if !r.problems.is_empty() {
            r.action = "ข้าม";
            c.invalid += 1;
            continue;
        }
        match r.vals[EMP_CODE].as_deref().and_then(|code| by_code.get(code)) {
            None => {
                r.action = "เพิ่มใหม่";
                c.new += 1;
            }
            Some(ex) => {
                if r.vals[12].is_none() {
                    r.vals[12] = ex["title_th"].as_str().map(str::to_owned);
                }
                r.diff = (0..FIELDS.len()).filter(|&f| f != EMP_CODE && ex[FIELDS[f]].as_str() != r.vals[f].as_deref()).map(|f| FIELDS[f]).collect();
                if r.diff.is_empty() {
                    r.action = "เหมือนเดิม";
                    c.same += 1;
                } else {
                    r.action = "อัปเดต";
                    c.changed += 1;
                }
            }
        }
    }
    Ok((parsed, c))
}

pub async fn preview(db: &PgPool, bytes: &[u8]) -> AppResult<Value> {
    let mut conn = db.acquire().await?;
    let (parsed, counts) = classify(&mut conn, bytes).await?;
    let rows: Vec<Value> = parsed.rows.iter().map(|r| {
        let mut m: Map<String, Value> = FIELDS.iter().zip(&r.vals).map(|(k, v)| (k.to_string(), json!(v))).collect();
        m.insert("row".into(), json!(r.row));
        m.insert("problems".into(), json!(r.problems));
        m.insert("action".into(), json!(r.action));
        m.insert("diff".into(), json!(r.diff));
        Value::Object(m)
    }).collect();
    Ok(json!({ "header": parsed.header, "rows": rows, "errors": parsed.errors, "summary": counts.json() }))
}

pub async fn commit(db: &PgPool, bytes: &[u8], actor_id: i64, filename: &str) -> AppResult<Value> {
    let mut tx = db.begin().await?;
    // นำเข้าทีละชุด: สองคนกดยืนยันพร้อมกันจะไม่เพิ่มรหัสเดียวกันซ้อนกัน
    sqlx::query("SELECT pg_advisory_xact_lock(3, 0)").execute(&mut *tx).await?;
    let (parsed, counts) = classify(&mut tx, bytes).await?;
    if !parsed.errors.is_empty() {
        return Err(AppError::bad(parsed.errors.join("; ")));
    }
    let (mut inserted, mut updated, mut skipped) = (0i32, 0i32, 0i32);
    let t = now_ms();
    for r in &parsed.rows {
        let v = &r.vals;
        match r.action {
            "เพิ่มใหม่" => {
                sqlx::query("INSERT INTO employees(branch, emp_code, first_th, last_th, first_en, last_en, nationality, nickname, department, position, start_date, probation_end, created_at, updated_at, title_th) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $13, $14)")
                    .bind(&v[0]).bind(&v[1]).bind(&v[2]).bind(&v[3]).bind(&v[4]).bind(&v[5]).bind(&v[6]).bind(&v[7]).bind(&v[8]).bind(&v[9]).bind(&v[10]).bind(&v[11]).bind(t).bind(&v[12])
                    .execute(&mut *tx).await?;
                inserted += 1;
            }
            "อัปเดต" => {
                sqlx::query("UPDATE employees SET branch = $1, first_th = $3, last_th = $4, first_en = $5, last_en = $6, nationality = $7, nickname = $8, department = $9, position = $10, start_date = $11, probation_end = $12, updated_at = $13, title_th = COALESCE($14, title_th) WHERE emp_code = $2")
                    .bind(&v[0]).bind(&v[1]).bind(&v[2]).bind(&v[3]).bind(&v[4]).bind(&v[5]).bind(&v[6]).bind(&v[7]).bind(&v[8]).bind(&v[9]).bind(&v[10]).bind(&v[11]).bind(t).bind(&v[12])
                    .execute(&mut *tx).await?;
                updated += 1;
            }
            _ => skipped += 1,
        }
    }
    sqlx::query("INSERT INTO import_batches(actor_id, filename, inserted, updated, skipped, created_at) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(actor_id).bind(filename).bind(inserted).bind(updated).bind(skipped).bind(t).execute(&mut *tx).await?;
    audit(&mut tx, Some(actor_id), "import_employees", filename, json!({ "inserted": inserted, "updated": updated, "skipped": skipped })).await?;
    tx.commit().await?;
    Ok(json!({ "inserted": inserted, "updated": updated, "skipped": skipped, "summary": counts.json() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thai_dates() {
        assert_eq!(parse_thai_date("05/01/2563").as_deref(), Some("2020-01-05"));
        assert_eq!(parse_thai_date("5/1/2020").as_deref(), Some("2020-01-05"));
        assert_eq!(parse_thai_date("2020-01-05T00:00:00").as_deref(), Some("2020-01-05"));
        assert_eq!(parse_thai_date("31/13/2563"), None);
        assert_eq!(parse_thai_date("เร็ว ๆ นี้"), None);
        assert_eq!(serial_to_iso(43835.0), "2020-01-05");
    }

    #[test]
    fn headers_map_to_fields() {
        let f = |name: &str| FIELDS.iter().position(|x| *x == name).unwrap();
        assert!(header_matches(f("first_th"), "ชื่อ (ภาษาไทย)") && !header_matches(f("first_th"), "นามสกุล (ภาษาไทย)") && !header_matches(f("first_th"), "ชื่อเล่น"));
        assert!(header_matches(f("last_th"), "นามสกุล (ภาษาไทย)"));
        assert!(header_matches(f("first_en"), "ชื่อ") && !header_matches(f("first_en"), "ชื่อเล่น"));
        assert!(header_matches(f("emp_code"), "รหัสพนักงาน") && header_matches(f("probation_end"), "วันสิ้นสุดทดลองงาน"));
    }

    #[test]
    fn sample_file_rows_and_problems() {
        let p = parse_employee_sheet(include_bytes!("../fixtures/employees-sample.xlsx")).unwrap();
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        let ok: Vec<&Rec> = p.rows.iter().filter(|r| r.problems.is_empty()).collect();
        assert_eq!((p.rows.len(), ok.len()), (4, 2), "{:?}", p.rows);
        let r = p.rows.iter().find(|r| r.vals[EMP_CODE].as_deref() == Some("00123")).expect("รหัสที่มีเลขศูนย์นำหน้าต้องอยู่ครบ");
        assert_eq!(r.vals[START_DATE].as_deref(), Some("2020-01-05"));
        assert!(p.rows.iter().any(|r| r.problems.iter().any(|x| x.starts_with("รหัสซ้ำกับแถว"))));
        assert!(p.rows.iter().any(|r| r.problems.iter().any(|x| x == "ไม่มีรหัสพนักงาน")));
        assert!(parse_employee_sheet(b"not an excel file").is_err());
    }
}
