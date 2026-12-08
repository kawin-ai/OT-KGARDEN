//! ตรรกะคำนวณ OT — ฟังก์ชันบริสุทธิ์ ไม่แตะฐานข้อมูล (ย้ายมาจาก server/otcalc.js ของระบบเดิม ต้องได้ผลตรงกันทุกกรณี)
//! หน่วยภายในทั้งหมดเป็น "นาที" และเวลาเป็น epoch milliseconds (UTC) · การแสดงผลใช้ Asia/Bangkok เสมอ
use std::collections::{BTreeMap, BTreeSet};

pub const TZ: &str = "Asia/Bangkok";
const TZ_OFFSET_MIN: i64 = 7 * 60; // ไทยไม่มี DST
const MIN_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CalcError {
    #[error("รูปแบบเวลาไม่ถูกต้อง: {0}")]
    BadFormat(String),
    #[error("เวลาไม่ถูกต้อง: {0}")]
    OutOfRange(String),
}

/// แปลง "HH:MM" เป็นนาทีนับจากเที่ยงคืน
pub fn hhmm_to_minutes(s: &str) -> Result<i64, CalcError> {
    let t = s.trim();
    let bad = || CalcError::BadFormat(s.to_string());
    let (h, m) = t.split_once(':').ok_or_else(bad)?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let (h, m): (i64, i64) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
    if h > 23 || m > 59 {
        return Err(CalcError::OutOfRange(s.to_string()));
    }
    Ok(h * 60 + m)
}

/// จำนวนวันนับจาก 1970-01-01 → (ปี, เดือน, วัน) ปฏิทินเกรกอเรียน
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// วันที่ท้องถิ่น (YYYY-MM-DD ตามเวลาไทย) ของ epoch ms
pub fn local_date(ms: i64) -> String {
    let (y, m, d) = civil_from_days((ms + TZ_OFFSET_MIN * MIN_MS).div_euclid(DAY_MS));
    format!("{y:04}-{m:02}-{d:02}")
}

/// epoch ms ของ "YYYY-MM-DD" + "HH:MM" ตามเวลาไทย
pub fn bkk_to_ms(date: &str, hhmm: &str) -> Result<i64, CalcError> {
    let bad = || CalcError::BadFormat(date.to_string());
    let mut it = date.split('-').map(|p| p.parse::<i64>());
    let (y, mo, d) = match (it.next(), it.next(), it.next(), it.next()) {
        (Some(Ok(y)), Some(Ok(mo)), Some(Ok(d)), None) => (y, mo, d),
        _ => return Err(bad()),
    };
    let min = hhmm_to_minutes(hhmm)?;
    Ok(days_from_civil(y, mo, d) * DAY_MS + (min - TZ_OFFSET_MIN) * MIN_MS)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Span {
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
}
impl Span {
    pub fn new(s: i64, e: i64) -> Self {
        Span { started_at: Some(s), ended_at: Some(e) }
    }
    pub fn open(s: i64) -> Self {
        Span { started_at: Some(s), ended_at: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BreakMode {
    #[default]
    Reported,
    None,
}

/// นโยบายของโครงการ: หน้าต่าง OT ("HH:MM"), การหักพัก, การปัดลงเป็นหน่วยนาที (None = ไม่ปัด)
#[derive(Debug, Clone, Default)]
pub struct Policy {
    pub window_start: Option<String>,
    pub window_end: Option<String>,
    pub break_mode: BreakMode,
    pub rounding: Option<i64>,
}
impl Policy {
    /// ค่า rounding ในฐานข้อมูลเป็นข้อความ: "none" หรือจำนวนนาที เช่น "15"
    pub fn rounding_from_str(s: &str) -> Option<i64> {
        s.trim().parse::<i64>().ok().filter(|u| *u > 0)
    }
}

/// ตัดช่วง [a,b) ให้อยู่ในหน้าต่าง OT ของวันนั้น (อิงวันที่ท้องถิ่นของเวลาเริ่ม)
pub fn clip_to_window(start: i64, end: i64, ws: Option<&str>, we: Option<&str>) -> Result<Option<(i64, i64)>, CalcError> {
    let (mut s, mut e) = (start, end);
    let day = local_date(start);
    if let Some(w) = ws.filter(|w| !w.is_empty()) {
        s = s.max(bkk_to_ms(&day, w)?);
    }
    if let Some(w) = we.filter(|w| !w.is_empty()) {
        e = e.min(bkk_to_ms(&day, w)?);
    }
    Ok((e > s).then_some((s, e)))
}

/// นาทีที่เข้าเงื่อนไข OT ของรายการหนึ่ง — ไม่ปัดเศษ ไม่หักพักอัตโนมัติ นอกจากนโยบายระบุ
pub fn eligible_minutes(seg: &Span, breaks: &[Span], policy: &Policy) -> Result<i64, CalcError> {
    let (Some(start), Some(end)) = (seg.started_at, seg.ended_at) else { return Ok(0) };
    if end <= start {
        return Ok(0);
    }
    let Some((s, e)) = clip_to_window(start, end, policy.window_start.as_deref(), policy.window_end.as_deref())? else {
        return Ok(0);
    };
    let mut total = (e - s) / MIN_MS;
    if policy.break_mode == BreakMode::Reported {
        for b in breaks {
            let (Some(bs), Some(be)) = (b.started_at, b.ended_at) else { continue };
            let (bs, be) = (bs.max(s), be.min(e));
            if be > bs {
                total -= (be - bs) / MIN_MS;
            }
        }
    }
    if let Some(unit) = policy.rounding.filter(|u| *u > 0) {
        total = total.div_euclid(unit) * unit;
    }
    Ok(total.max(0))
}

/// นาที → ชั่วโมงทศนิยม 2 ตำแหน่ง (90 → "1.50")
pub fn minutes_to_hours(min: i64) -> String {
    // ปัดครึ่งขึ้นแบบจำนวนเต็ม ให้ตรงกับ Math.round ของระบบเดิม
    let hundredths = (min * 100 + 30).div_euclid(60);
    let sign = if hundredths < 0 { "-" } else { "" };
    let h = hundredths.abs();
    format!("{sign}{}.{:02}", h / 100, h % 100)
}

/// รวมช่วงเวลาที่ทับซ้อน คืนนาทีรวมแบบไม่นับซ้ำ
pub fn union_minutes(intervals: &[Span]) -> i64 {
    let mut iv: Vec<(i64, i64)> = intervals
        .iter()
        .filter_map(|i| Some((i.started_at?, i.ended_at?)))
        .filter(|(s, e)| e > s)
        .collect();
    iv.sort();
    let (mut total, mut cur): (i64, Option<(i64, i64)>) = (0, None);
    for (s, e) in iv {
        match cur.as_mut() {
            Some(c) if s <= c.1 => c.1 = c.1.max(e),
            Some(c) => {
                total += c.1 - c.0;
                cur = Some((s, e));
            }
            None => cur = Some((s, e)),
        }
    }
    if let Some(c) = cur {
        total += c.1 - c.0;
    }
    total / MIN_MS
}

/// ช่วง [s1,e1) กับ [s2,e2) ทับซ้อนกันหรือไม่ (ชนขอบไม่ถือว่าทับ · None = ยังไม่จบ)
pub fn overlaps(s1: i64, e1: Option<i64>, s2: i64, e2: Option<i64>) -> bool {
    s1 < e2.unwrap_or(i64::MAX) && s2 < e1.unwrap_or(i64::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    pub id: Option<i64>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
}

/// ตรวจว่า candidate ทับซ้อนกับรายการเดิมของพนักงานคนเดียวกันหรือไม่ (ข้าม JOB และข้ามโรงงาน)
pub fn find_overlap<'a>(candidate: &Interval, existing: &'a [Interval]) -> Option<&'a Interval> {
    existing
        .iter()
        .filter(|x| !(x.id.is_some() && x.id == candidate.id))
        .find(|x| overlaps(candidate.started_at, candidate.ended_at, x.started_at, x.ended_at))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Working,
    Pending,
    PendingHr,
    Approved,
    Returned,
    Rejected,
}
impl Status {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "working" => Self::Working,
            "pending" => Self::Pending,
            "pending_hr" => Self::PendingHr,
            "approved" => Self::Approved,
            "returned" => Self::Returned,
            "rejected" => Self::Rejected,
            _ => return None,
        })
    }
}

/// แถวสรุปของรายการ OT หนึ่งรายการ (เฉพาะฟิลด์ที่ใช้รวมยอด)
#[derive(Debug, Clone)]
pub struct EntryRow {
    pub status: Status,
    pub reported_minutes: Option<i64>,
    pub approved_minutes: Option<i64>,
    pub employee_id: i64,
    pub factory_id: Option<i64>,
    pub job_id: Option<i64>,
    pub date: String,
    pub needs_review: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub approved_minutes: i64,
    pub pending_minutes: i64,
    pub employees: usize,
    pub pending_count: usize,
    pub issue_count: usize,
    pub entries: usize,
    pub approved_hours: String,
    pub pending_hours: String,
}

/// สรุปชั่วโมงแบบแยก "รอตรวจ" กับ "อนุมัติแล้ว" — หน่วยรวมเป็น คน-นาที
pub fn summarize(entries: &[EntryRow]) -> Summary {
    let (mut a, mut p, mut pc, mut ic) = (0i64, 0i64, 0usize, 0usize);
    let mut emps = BTreeSet::new();
    for e in entries {
        match e.status {
            Status::Approved => {
                a += e.approved_minutes.unwrap_or(0);
                emps.insert(e.employee_id);
            }
            Status::Pending | Status::PendingHr => {
                p += e.reported_minutes.unwrap_or(0);
                pc += 1;
                emps.insert(e.employee_id);
            }
            Status::Working => {
                emps.insert(e.employee_id);
            }
            _ => {}
        }
        if e.needs_review || e.status == Status::Returned {
            ic += 1;
        }
    }
    Summary {
        approved_minutes: a,
        pending_minutes: p,
        employees: emps.len(),
        pending_count: pc,
        issue_count: ic,
        entries: entries.len(),
        approved_hours: minutes_to_hours(a),
        pending_hours: minutes_to_hours(p),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupTotal<K> {
    pub key: K,
    pub approved_minutes: i64,
    pub pending_minutes: i64,
    pub employees: usize,
    pub days: usize,
    pub count: usize,
    pub approved_hours: String,
    pub pending_hours: String,
}

/// จัดกลุ่มรวมยอดตามคีย์ (เช่น โรงงาน, JOB, พนักงาน, วันที่) — คีย์ None ถูกข้าม · ลำดับกลุ่มตามที่พบครั้งแรก
pub fn group_totals<K: Ord + Clone>(entries: &[EntryRow], key_fn: impl Fn(&EntryRow) -> Option<K>) -> Vec<GroupTotal<K>> {
    struct Acc<'a> {
        a: i64,
        p: i64,
        emps: BTreeSet<i64>,
        days: BTreeSet<&'a str>,
        count: usize,
    }
    let mut order: Vec<K> = Vec::new();
    let mut map: BTreeMap<K, Acc> = BTreeMap::new();
    for e in entries {
        let Some(k) = key_fn(e) else { continue };
        let g = map.entry(k.clone()).or_insert_with(|| {
            order.push(k.clone());
            Acc { a: 0, p: 0, emps: BTreeSet::new(), days: BTreeSet::new(), count: 0 }
        });
        match e.status {
            Status::Approved => g.a += e.approved_minutes.unwrap_or(0),
            Status::Pending | Status::PendingHr => g.p += e.reported_minutes.unwrap_or(0),
            _ => {}
        }
        if matches!(e.status, Status::Approved | Status::Pending | Status::PendingHr) {
            g.emps.insert(e.employee_id);
            g.days.insert(e.date.as_str());
        }
        g.count += 1;
    }
    order
        .into_iter()
        .map(|k| {
            let g = &map[&k];
            GroupTotal {
                key: k,
                approved_minutes: g.a,
                pending_minutes: g.p,
                employees: g.emps.len(),
                days: g.days.len(),
                count: g.count,
                approved_hours: minutes_to_hours(g.a),
                pending_hours: minutes_to_hours(g.p),
            }
        })
        .collect()
}

/// รายการที่ "ลืมจบงาน": ยังทำอยู่และเลยเวลาเลิกตามแผนมาเกิน grace_minutes (ค่าเดิมของระบบ = 180)
pub fn is_forgot_to_end(started_at: i64, ended_at: Option<i64>, status: Status, planned_end: Option<&str>, now_ms: i64, grace_minutes: i64) -> Result<bool, CalcError> {
    if ended_at.is_some() || status != Status::Working {
        return Ok(false);
    }
    let limit = match planned_end.filter(|p| !p.is_empty()) {
        Some(p) => bkk_to_ms(&local_date(started_at), p)? + grace_minutes * MIN_MS,
        None => started_at + (8 * 60 + grace_minutes) * MIN_MS,
    };
    Ok(now_ms > limit)
}

#[cfg(test)]
mod tests {
    //! ชุดทดสอบเดียวกับ test/otcalc.test.js ของระบบเดิม (9 ข้อ) + กรณีขอบของการแปลงวันที่/ปัดเศษ
    use super::*;

    const D: &str = "2026-12-07";
    fn at(h: &str) -> i64 {
        bkk_to_ms(D, h).unwrap()
    }
    fn elig(s: &str, e: &str) -> i64 {
        eligible_minutes(&Span::new(at(s), at(e)), &[], &Policy::default()).unwrap()
    }
    fn row(status: Status, approved: Option<i64>, reported: Option<i64>, emp: i64, factory: Option<i64>, job: Option<i64>, needs_review: bool) -> EntryRow {
        EntryRow { status, approved_minutes: approved, reported_minutes: reported, employee_id: emp, factory_id: factory, job_id: job, date: D.into(), needs_review }
    }

    #[test]
    fn ninety_minutes_is_1_50_hours() {
        assert_eq!(elig("17:00", "18:30"), 90);
        assert_eq!(minutes_to_hours(90), "1.50");
        assert_eq!(elig("17:00", "19:00"), 120);
        assert_eq!(minutes_to_hours(120), "2.00");
        assert_eq!(minutes_to_hours(105), "1.75");
    }

    #[test]
    fn breaks_as_reported_no_auto_rounding() {
        let m = eligible_minutes(&Span::new(at("17:00"), at("19:00")), &[Span::new(at("17:30"), at("17:45"))], &Policy::default()).unwrap();
        assert_eq!(m, 105);
        assert_eq!(elig("17:00", "18:07"), 67); // ไม่ปัด
        let p = Policy { rounding: Policy::rounding_from_str("15"), ..Default::default() };
        assert_eq!(eligible_minutes(&Span::new(at("17:00"), at("18:07")), &[], &p).unwrap(), 60); // ปัดเฉพาะเมื่อมีนโยบาย
        assert_eq!(Policy::rounding_from_str("none"), None);
    }

    #[test]
    fn ot_window_excludes_time_before_17() {
        let p = Policy { window_start: Some("17:00".into()), ..Default::default() };
        assert_eq!(eligible_minutes(&Span::new(at("16:40"), at("18:30")), &[], &p).unwrap(), 90);
        assert_eq!(eligible_minutes(&Span::new(at("15:00"), at("16:30")), &[], &p).unwrap(), 0);
    }

    #[test]
    fn consecutive_jobs_total_two_hours_without_double_count() {
        let (a, b) = (Span::new(at("17:00"), at("18:00")), Span::new(at("18:00"), at("19:00")));
        let pol = Policy::default();
        assert_eq!(eligible_minutes(&a, &[], &pol).unwrap() + eligible_minutes(&b, &[], &pol).unwrap(), 120);
        assert_eq!(union_minutes(&[a, b]), 120);
        assert_eq!(union_minutes(&[a, Span::new(at("17:30"), at("19:00"))]), 120); // ทับซ้อน → ไม่เพิ่ม
    }

    #[test]
    fn overlap_touching_edges_ok_open_entry_blocks() {
        let ex = [Interval { id: Some(1), started_at: at("17:00"), ended_at: Some(at("18:00")) }];
        assert_eq!(find_overlap(&Interval { id: None, started_at: at("18:00"), ended_at: Some(at("19:00")) }, &ex), None);
        assert!(find_overlap(&Interval { id: None, started_at: at("17:30"), ended_at: Some(at("19:00")) }, &ex).is_some());
        let open = [Interval { id: Some(2), started_at: at("17:00"), ended_at: None }];
        assert!(find_overlap(&Interval { id: None, started_at: at("18:00"), ended_at: None }, &open).is_some());
        // แก้รายการตัวเอง ไม่นับว่าทับกับตัวเอง
        assert_eq!(find_overlap(&Interval { id: Some(1), started_at: at("17:10"), ended_at: Some(at("17:50")) }, &ex), None);
    }

    #[test]
    fn summarize_separates_pending_and_approved() {
        let es = [
            row(Status::Approved, Some(120), None, 1, None, None, false),
            row(Status::Approved, Some(120), None, 2, None, None, false),
            row(Status::Approved, Some(120), None, 3, None, None, false),
            row(Status::Pending, None, Some(90), 1, None, None, false),
            row(Status::Working, None, None, 4, None, None, true),
        ];
        let s = summarize(&es);
        assert_eq!(s.approved_hours, "6.00"); // 3 คน × 2 ชม. = 6 คน-ชั่วโมง
        assert_eq!(s.pending_hours, "1.50");
        assert_eq!(s.employees, 4);
        assert_eq!(s.pending_count, 1);
        assert_eq!(s.issue_count, 1);
    }

    #[test]
    fn totals_by_employee_job_factory_agree() {
        let es = [
            row(Status::Approved, Some(60), None, 1, Some(1), Some(1), false),
            row(Status::Approved, Some(60), None, 1, Some(1), Some(4), false),
            row(Status::Approved, Some(120), None, 2, Some(2), Some(9), false),
            row(Status::Pending, None, Some(30), 2, Some(2), Some(9), false),
        ];
        let total = summarize(&es).approved_minutes;
        fn sum<K>(g: Vec<GroupTotal<K>>) -> i64 {
            g.iter().map(|x| x.approved_minutes).sum()
        }
        assert_eq!(sum(group_totals(&es, |e| Some(e.employee_id))), total);
        assert_eq!(sum(group_totals(&es, |e| e.job_id)), total);
        assert_eq!(sum(group_totals(&es, |e| e.factory_id)), total);
        assert_eq!(total, 240);
        let by_emp = group_totals(&es, |e| Some(e.employee_id));
        assert_eq!((by_emp[1].key, by_emp[1].pending_minutes, by_emp[1].employees, by_emp[1].days, by_emp[1].count), (2, 30, 1, 1, 2));
    }

    #[test]
    fn forgot_to_end_flags_after_planned_end_plus_grace() {
        let s = at("17:00");
        assert!(!is_forgot_to_end(s, None, Status::Working, Some("19:00"), at("20:00"), 180).unwrap());
        assert!(is_forgot_to_end(s, None, Status::Working, Some("19:00"), at("22:00") + 60_000, 180).unwrap());
        assert_eq!(eligible_minutes(&Span::open(s), &[], &Policy::default()).unwrap(), 0);
        // ไม่มีเวลาเลิกตามแผน → 8 ชม. + ช่วงผ่อนผัน
        assert!(!is_forgot_to_end(s, None, Status::Working, None, s + 11 * 60 * 60_000, 180).unwrap());
        assert!(is_forgot_to_end(s, None, Status::Working, None, s + 11 * 60 * 60_000 + 1, 180).unwrap());
    }

    #[test]
    fn thai_local_date() {
        assert_eq!(local_date(at("23:30")), D);
        assert_eq!(local_date(bkk_to_ms(D, "00:10").unwrap()), D);
        // ค่าที่รู้แน่นอน: 2026-12-07 00:00 เวลาไทย = 2026-12-06T17:00:00Z
        assert_eq!(bkk_to_ms(D, "00:00").unwrap(), 1_796_576_400_000);
        assert_eq!(local_date(1_796_576_399_999), "2026-12-06");
        assert_eq!(local_date(bkk_to_ms("2028-02-29", "12:00").unwrap()), "2028-02-29"); // ปีอธิกสุรทิน
        assert_eq!(local_date(bkk_to_ms("2027-01-01", "00:00").unwrap() - 1), "2026-12-31");
    }

    #[test]
    fn time_parsing_and_hour_rounding_edges() {
        assert_eq!(hhmm_to_minutes(" 7:05 "), Ok(425));
        assert!(matches!(hhmm_to_minutes("24:00"), Err(CalcError::OutOfRange(_))));
        assert!(matches!(hhmm_to_minutes("17.00"), Err(CalcError::BadFormat(_))));
        assert!(matches!(hhmm_to_minutes("17:5"), Err(CalcError::BadFormat(_))));
        // ตรงกับ (Math.round(min/60*100)/100).toFixed(2) ของระบบเดิม
        assert_eq!(minutes_to_hours(0), "0.00");
        assert_eq!(minutes_to_hours(1), "0.02");
        assert_eq!(minutes_to_hours(20), "0.33");
        assert_eq!(minutes_to_hours(40), "0.67");
        assert_eq!(minutes_to_hours(67), "1.12");
        assert_eq!(minutes_to_hours(615), "10.25");
    }
}
