//! ทดสอบ API กับ PostgreSQL จริง — แต่ละการทดสอบใช้ schema ของตัวเอง แล้วลบทิ้งตอนจบ
//! ต้องตั้ง TEST_DATABASE_URL (ไม่ตั้ง = ข้าม) · ไม่มี LINE token → ข้อความที่จะส่งถูกเก็บใน line_outbox ให้ตรวจ
use std::{path::PathBuf, sync::Arc};

use axum::{body::Body, http::{Request, StatusCode}, Router};
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sha2::Sha256;
use sqlx::{postgres::PgPoolOptions, PgPool};
use tower::ServiceExt;

use crate::{i18n::tr, routes::router, state::{now_ms, AppState, Config}};

const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const SECRET: &str = "testsecret";

struct T {
    app: Router,
    db: PgPool,
    admin: PgPool,
    schema: String,
    data_dir: PathBuf,
}
impl T {
    async fn new() -> Option<T> {
        let url = std::env::var("TEST_DATABASE_URL").ok()?;
        let schema = format!("t_{:x}_{:x}", now_ms(), rand::random::<u32>());
        let admin = PgPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        sqlx::query(&format!("CREATE SCHEMA {schema}")).execute(&admin).await.unwrap();
        let sp = schema.clone();
        let db = PgPoolOptions::new().max_connections(5)
            .after_connect(move |conn, _| { let sp = sp.clone(); Box::pin(async move { sqlx::query(&format!("SET search_path TO {sp}")).execute(conn).await.map(|_| ()) }) })
            .connect(&url).await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO factories(id, code, name) VALUES (1, 'F1', 'โรงงาน 1'), (2, 'F2', 'โรงงาน 2');
             INSERT INTO areas(id, factory_id, name) VALUES (1, 1, 'ลานหน้า'), (2, 2, 'โกดัง');
             INSERT INTO projects(id, factory_id, name, is_template) VALUES (1, 1, 'ดูแลสถานที่ F1', FALSE), (2, 2, 'ดูแลสถานที่ F2', FALSE), (3, NULL, 'แม่แบบ', TRUE);
             INSERT INTO jobs(id, project_id, seq_no, name) VALUES (1, 1, 1, 'ตัดหญ้า'), (2, 1, 2, 'ทาสี'), (3, 2, 1, 'กวาดโกดัง'), (4, 3, 1, 'งานแม่แบบ');
             INSERT INTO employees(id, emp_code, first_th, nickname, department, role, created_at, updated_at) VALUES
               (1, 'D001', 'สมชาย', 'ชาย', 'การผลิต', 'employee', 0, 0), (2, 'D002', 'สมหญิง', 'หญิง', 'การผลิต', 'employee', 0, 0),
               (3, 'D003', 'อาทิตย์', 'ทิตย์', 'คลังสินค้า', 'employee', 0, 0), (4, 'D101', 'เดชา', NULL, NULL, 'supervisor', 0, 0),
               (5, 'D102', 'หัวหน้า B', NULL, NULL, 'supervisor', 0, 0), (6, 'OLD1', 'ลาออก', NULL, NULL, 'employee', 0, 0);
             UPDATE employees SET active = FALSE WHERE emp_code = 'OLD1';
             INSERT INTO supervisor_factories(employee_id, factory_id) VALUES (4, 1), (5, 2);
             -- ใส่ id เองแล้วต้องเลื่อนตัวนับ ไม่งั้นแถวถัดไปที่ระบบสร้างจะชน id เดิม
             SELECT setval(pg_get_serial_sequence(t, 'id'), 1000) FROM unnest(ARRAY['factories', 'areas', 'projects', 'jobs', 'employees', 'ot_entries']) AS t;",
        ).execute(&db).await.unwrap();
        let data_dir = std::env::temp_dir().join(&schema);
        let cfg = Config { channel_secret: SECRET.into(), base_url: "https://ot.example".into(), dev: true, ..Default::default() };
        let state = AppState { db: db.clone(), cfg: Arc::new(cfg), http: reqwest::Client::new(), data_dir: data_dir.clone() };
        Some(T { app: router(state), db, admin, schema, data_dir })
    }
    async fn done(self) {
        self.db.close().await;
        sqlx::query(&format!("DROP SCHEMA {} CASCADE", self.schema)).execute(&self.admin).await.unwrap();
        let _ = std::fs::remove_dir_all(&self.data_dir);
    }
    async fn raw(&self, method: &str, path: &str, token: Option<&str>, body: Vec<u8>, headers: &[(&str, &str)]) -> (StatusCode, Vec<u8>) {
        let mut req = Request::builder().method(method).uri(path).header("content-type", "application/json");
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = self.app.clone().oneshot(req.body(Body::from(body)).unwrap()).await.unwrap();
        let status = res.status();
        (status, res.into_body().collect().await.unwrap().to_bytes().to_vec())
    }
    async fn call(&self, method: &str, path: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        let bytes = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
        let (s, b) = self.raw(method, path, token, bytes, &[]).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }
    async fn login(&self, code: &str) -> String {
        let (s, v) = self.call("POST", "/api/dev/login", None, json!({ "empCode": code })).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["token"].as_str().unwrap().to_string()
    }
    /// ส่ง webhook พร้อมลายเซ็นที่ถูกต้อง
    async fn hook(&self, events: Value) {
        let body = json!({ "events": events }).to_string().into_bytes();
        let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
        mac.update(&body);
        let sig = STANDARD.encode(mac.finalize().into_bytes());
        let (s, _) = self.raw("POST", "/api/line/webhook", None, body, &[("x-line-signature", &sig)]).await;
        assert_eq!(s, StatusCode::OK);
    }
    /// ข้อความที่บอทตอบด้วย replyToken นี้ (แต่ละแถว = การตอบหนึ่งครั้ง)
    async fn replies(&self, reply_token: &str) -> Vec<Value> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT payload FROM line_outbox WHERE reply_token = $1 ORDER BY id").bind(reply_token).fetch_all(&self.db).await.unwrap();
        rows.iter().map(|p| serde_json::from_str::<Value>(p).unwrap()["messages"].clone()).collect()
    }
}

macro_rules! db_test {
    ($t:ident) => {
        let Some($t) = T::new().await else {
            eprintln!("ข้าม: ไม่ได้ตั้ง TEST_DATABASE_URL");
            return;
        };
    };
}

#[tokio::test]
async fn employee_start_progress_finish_flow() {
    db_test!(t);
    let (s, v) = t.call("GET", "/api/health", None, Value::Null).await;
    assert_eq!((s, v["tables"].as_i64()), (StatusCode::OK, Some(21)));
    assert_eq!(t.call("GET", "/api/me", None, Value::Null).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.call("GET", "/api/nope", None, Value::Null).await.0, StatusCode::NOT_FOUND);

    let d1 = t.login("D001").await;
    let me = t.call("GET", "/api/me", Some(&d1), Value::Null).await.1;
    assert_eq!((me["emp_code"].as_str(), me["role"].as_str()), (Some("D001"), Some("employee")));
    let fs = t.call("GET", "/api/factories", Some(&d1), Value::Null).await.1;
    assert_eq!((fs.as_array().unwrap().len(), fs[0]["areas"][0]["name"].as_str()), (2, Some("ลานหน้า")));
    let ps = t.call("GET", "/api/projects?factoryId=1", Some(&d1), Value::Null).await.1;
    assert_eq!((ps.as_array().unwrap().len(), ps[0]["jobs"].as_array().unwrap().len()), (1, 2));

    // เริ่มงาน: ต้องมีรูปก่อนทำงาน, JOB ต้องอยู่ในโรงงานที่เลือก, แม่แบบใช้เริ่มงานไม่ได้
    let start = |extra: Value| { let mut b = json!({ "factoryId": 1, "projectId": 1, "jobId": 1, "areaId": 1, "plannedEnd": "19:00" }); b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone()); b };
    let (s, v) = t.call("POST", "/api/entries", Some(&d1), start(json!({ "clientKey": "k1" }))).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("ต้องแนบรูปก่อนทำงานอย่างน้อย 1 รูป")));
    assert_eq!(t.call("POST", "/api/entries", Some(&d1), start(json!({ "beforePhoto": PNG, "factoryId": 2 }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", "/api/entries", Some(&d1), start(json!({ "beforePhoto": PNG, "projectId": 3, "jobId": 4 }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", "/api/entries", Some(&d1), start(json!({ "beforePhoto": PNG, "plannedEnd": "23:59" }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", "/api/entries", Some(&d1), start(json!({ "beforePhoto": "data:text/plain;base64,aGk=" }))).await.0, StatusCode::BAD_REQUEST);
    let (s, e) = t.call("POST", "/api/entries", Some(&d1), start(json!({ "beforePhoto": PNG, "clientKey": "k1" }))).await;
    assert_eq!(s, StatusCode::CREATED, "{e}");
    let id = e["id"].as_i64().unwrap();
    assert!(e["entry_no"].as_str().unwrap().starts_with("OT-25") && e["entry_no"].as_str().unwrap().ends_with("-00001"), "{}", e["entry_no"]);
    assert_eq!((e["status"].as_str(), e["job_name"].as_str(), e["photos"][0]["phase"].as_str(), e["planned_end"].as_str()), (Some("working"), Some("ตัดหญ้า"), Some("before"), Some("19:00")));
    // ส่งซ้ำด้วย clientKey เดิม (เน็ตหลุด) → ได้รายการเดิม ไม่สร้างใหม่ · เริ่มงานใหม่ทั้งที่ยังไม่จบ → 409
    let (s, dup) = t.call("POST", "/api/entries", Some(&d1), start(json!({ "beforePhoto": PNG, "clientKey": "k1" }))).await;
    assert_eq!((s, dup["id"].as_i64(), dup["duplicate"].as_bool()), (StatusCode::OK, Some(id), Some(true)));
    let (s, v) = t.call("POST", "/api/entries", Some(&d1), start(json!({ "beforePhoto": PNG, "jobId": 2 }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(t.call("GET", "/api/my/current", Some(&d1), Value::Null).await.1["id"].as_i64(), Some(id));

    // สิทธิ์ดู: เจ้าของ + หัวหน้าโรงงานนั้น ดูได้ · พนักงานอื่น/หัวหน้าโรงงานอื่น ดูไม่ได้ และแก้ไม่ได้
    let (d2, sup1, sup2) = (t.login("D002").await, t.login("D101").await, t.login("D102").await);
    let path = format!("/api/entries/{id}");
    assert_eq!(t.call("GET", &path, Some(&sup1), Value::Null).await.0, StatusCode::OK);
    assert_eq!(t.call("GET", &path, Some(&d2), Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(t.call("GET", &path, Some(&sup2), Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &format!("{path}/notes"), Some(&d2), json!({ "note": "x" })).await.0, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", &format!("{path}/photos"), Some(&d2), json!({ "phase": "during", "dataUrl": PNG })).await.0, StatusCode::FORBIDDEN);
    assert_eq!(t.call("POST", &format!("{path}/finish"), Some(&d2), json!({ "result": "done", "afterPhoto": PNG })).await.0, StatusCode::NOT_FOUND);
    let photo_id = e["photos"][0]["id"].as_i64().unwrap();
    let (s, bytes) = t.raw("GET", &format!("/api/photos/{photo_id}"), Some(&d1), vec![], &[]).await;
    assert_eq!((s, &bytes[1..4]), (StatusCode::OK, &b"PNG"[..]));
    assert_eq!(t.raw("GET", &format!("/api/photos/{photo_id}"), Some(&d2), vec![], &[]).await.0, StatusCode::FORBIDDEN);
    assert_eq!(t.raw("GET", &format!("/api/photos/{photo_id}"), None, vec![], &[]).await.0, StatusCode::UNAUTHORIZED);

    // ระหว่างทำงาน: บันทึกความคืบหน้า รูป พัก — เลื่อนเวลาเริ่มย้อนไป 90 นาทีเพื่อจำลองว่าทำมาแล้ว
    let started = now_ms() - 90 * 60_000;
    sqlx::query("UPDATE ot_entries SET started_at = $1 WHERE id = $2").bind(started).bind(id).execute(&t.db).await.unwrap();
    assert_eq!(t.call("POST", &format!("{path}/notes"), Some(&d1), json!({ "note": "ตัดไปครึ่งสนาม" })).await.0, StatusCode::OK);
    assert_eq!(t.call("POST", &format!("{path}/notes"), Some(&d1), json!({ "note": "  " })).await.0, StatusCode::BAD_REQUEST);
    let (s, p) = t.call("POST", &format!("{path}/photos"), Some(&d1), json!({ "phase": "during", "dataUrl": PNG, "clientKey": "p1" })).await;
    assert_eq!((s, p["duplicate"].as_bool()), (StatusCode::CREATED, Some(false)));
    let (s, p2) = t.call("POST", &format!("{path}/photos"), Some(&d1), json!({ "phase": "during", "dataUrl": PNG, "clientKey": "p1" })).await;
    assert_eq!((s, p2["id"].as_i64()), (StatusCode::OK, p["id"].as_i64()));
    assert_eq!(t.call("POST", &format!("{path}/photos"), Some(&d1), json!({ "phase": "selfie", "dataUrl": PNG })).await.0, StatusCode::BAD_REQUEST);
    let brk = |a: i64, b: i64| json!({ "startedAt": started + a * 60_000, "endedAt": started + b * 60_000 });
    assert_eq!(t.call("POST", &format!("{path}/breaks"), Some(&d1), brk(30, 45)).await.0, StatusCode::OK);
    assert_eq!(t.call("POST", &format!("{path}/breaks"), Some(&d1), brk(45, 30)).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", &format!("{path}/breaks"), Some(&d1), brk(-10, 5)).await.0, StatusCode::BAD_REQUEST);

    // สรุปก่อนจบ: 90 นาที − พัก 15 = 75 นาที = 1.25 ชม. · จบงานต้องมีผลงานและรูปหลังทำงาน
    let pv = t.call("POST", &format!("{path}/preview-finish"), Some(&d1), Value::Null).await.1;
    assert_eq!((pv["reported_minutes"].as_i64(), pv["reported_hours"].as_str(), pv["break_minutes"].as_i64(), pv["has_after"].as_bool()), (Some(75), Some("1.25"), Some(15), Some(false)));
    assert_eq!(t.call("POST", &format!("{path}/finish"), Some(&d1), json!({ "afterPhoto": PNG })).await.0, StatusCode::BAD_REQUEST);
    let (s, v) = t.call("POST", &format!("{path}/finish"), Some(&d1), json!({ "result": "done" })).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("ต้องมีรูปหลังทำงานอย่างน้อย 1 รูป")));
    let fin = json!({ "result": "partial", "noteDone": "ตัดหญ้าหน้าโรงงาน", "notePending": "หลังโรงงาน", "afterPhoto": PNG, "clientKey": "f1" });
    let (s, f) = t.call("POST", &format!("{path}/finish"), Some(&d1), fin.clone()).await;
    assert_eq!(s, StatusCode::OK, "{f}");
    assert_eq!((f["status"].as_str(), f["reported_minutes"].as_i64(), f["hours_reported"].as_str(), f["result"].as_str(), f["needs_review"].as_bool(), f["duplicate"].as_bool()),
        (Some("pending"), Some(75), Some("1.25"), Some("partial"), Some(false), Some(false)));
    assert_eq!((f["photos"].as_array().unwrap().len(), f["history"][0]["action"].as_str(), f["notes"][0]["note"].as_str()), (3, Some("submit"), Some("ตัดไปครึ่งสนาม")));
    // กดจบซ้ำด้วย clientKey เดิม → ไม่ส่งตรวจซ้ำ · ไม่มี clientKey → ปฏิเสธเพราะสถานะไม่ใช่กำลังทำ
    let (s, f2) = t.call("POST", &format!("{path}/finish"), Some(&d1), fin).await;
    assert_eq!((s, f2["duplicate"].as_bool(), f2["history"].as_array().unwrap().len()), (StatusCode::OK, Some(true), 1));
    assert_eq!(t.call("POST", &format!("{path}/finish"), Some(&d1), json!({ "result": "done" })).await.0, StatusCode::BAD_REQUEST);

    let sum = t.call("GET", "/api/my/summary", Some(&d1), Value::Null).await.1;
    assert_eq!((sum["pendingMinutes"].as_i64(), sum["pendingHours"].as_str(), sum["approvedHours"].as_str()), (Some(75), Some("1.25"), Some("0.00")));
    let list = t.call("GET", "/api/my/entries", Some(&d1), Value::Null).await.1;
    assert_eq!((list.as_array().unwrap().len(), list[0]["has_before"].as_bool(), list[0]["has_after"].as_bool()), (1, Some(true), Some(true)));
    assert_eq!(t.call("GET", "/api/my/entries", Some(&d2), Value::Null).await.1.as_array().unwrap().len(), 0);
    assert!(t.call("GET", "/api/my/current", Some(&d1), Value::Null).await.1.is_null());

    // งานถัดไปได้เลขที่ถัดไป · ขอแก้เวลาต้องมีเหตุผล และติดธงให้หัวหน้าตรวจ (ไม่แก้เวลาระบบ)
    let (s, e2) = t.call("POST", "/api/entries", Some(&d1), start(json!({ "beforePhoto": PNG, "jobId": 2 }))).await;
    assert_eq!(s, StatusCode::CREATED, "{e2}");
    assert!(e2["entry_no"].as_str().unwrap().ends_with("-00002"));
    let p2 = format!("/api/entries/{}", e2["id"]);
    assert_eq!(t.call("POST", &format!("{p2}/time-fix"), Some(&d1), json!({ "userEndedAt": 1 })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", &format!("{p2}/time-fix"), Some(&d1), json!({ "userStartedAt": 5, "reason": "ลืมกดเริ่ม" })).await.0, StatusCode::OK);
    let after = t.call("GET", &p2, Some(&d1), Value::Null).await.1;
    assert_eq!((after["needs_review"].as_bool(), after["user_started_at"].as_i64(), after["started_at"].as_i64()), (Some(true), Some(5), e2["started_at"].as_i64()));

    // ออกจากระบบแล้ว token ใช้ไม่ได้
    assert_eq!(t.call("POST", "/api/logout", Some(&d1), Value::Null).await.0, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/me", Some(&d1), Value::Null).await.0, StatusCode::UNAUTHORIZED);
    t.done().await;
}

#[tokio::test]
async fn simultaneous_starts_create_only_one_working_entry() {
    db_test!(t);
    let d1 = t.login("D001").await;
    let body = |job: i64| json!({ "factoryId": 1, "projectId": 1, "jobId": job, "beforePhoto": PNG });
    let (a, b, c) = tokio::join!(
        t.call("POST", "/api/entries", Some(&d1), body(1)),
        t.call("POST", "/api/entries", Some(&d1), body(2)),
        t.call("POST", "/api/entries", Some(&d1), body(1)),
    );
    let mut codes = [a.0.as_u16(), b.0.as_u16(), c.0.as_u16()];
    codes.sort();
    assert_eq!(codes, [201, 409, 409]);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ot_entries").fetch_one(&t.db).await.unwrap();
    assert_eq!(n, 1);
    // คนละคนเริ่มพร้อมกันได้ และได้เลขที่ไม่ซ้ำกัน
    let (d2, d3) = (t.login("D002").await, t.login("D003").await);
    let (x, y) = tokio::join!(t.call("POST", "/api/entries", Some(&d2), body(1)), t.call("POST", "/api/entries", Some(&d3), body(2)));
    assert_eq!((x.0, y.0), (StatusCode::CREATED, StatusCode::CREATED));
    assert_ne!(x.1["entry_no"], y.1["entry_no"]);
    t.done().await;
}

#[tokio::test]
async fn link_account_language_and_line_webhook() {
    db_test!(t);
    // ล็อกอินสาธิต: ใช้ได้เฉพาะจากเครื่องนี้ — ผ่านอุโมงค์ภายนอกถูกปิด · พนักงานที่ปิดใช้งานเข้าไม่ได้
    let (s, _) = t.raw("POST", "/api/dev/login", None, br#"{"empCode":"D001"}"#.to_vec(), &[("x-forwarded-for", "203.0.113.9"), ("x-forwarded-host", "x.ngrok-free.dev")]).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(t.call("POST", "/api/dev/login", None, json!({ "empCode": "OLD1" })).await.0, StatusCode::BAD_REQUEST);

    // กรอกแค่รหัส → ระบบบอกชื่อจากรายชื่อพนักงาน · รหัสที่ไม่มี/ปิดใช้งาน → ขอผูกไม่ได้
    let lk = t.call("POST", "/api/auth/emp-lookup", None, json!({ "empCode": " D003 " })).await.1;
    assert_eq!((lk["found"].as_bool(), lk["name"].as_str(), lk["department"].as_str()), (Some(true), Some("อาทิตย์ (ทิตย์)"), Some("คลังสินค้า")));
    assert_eq!(t.call("POST", "/api/auth/emp-lookup", None, json!({ "empCode": "OLD1" })).await.1["found"].as_bool(), Some(false));
    assert_eq!(t.call("POST", "/api/auth/link-request", None, json!({ "devLineUserId": "Unew-1", "empCode": "NOPE" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("POST", "/api/auth/link-request", None, json!({ "empCode": "D003" })).await.0, StatusCode::BAD_REQUEST);
    // userId ที่หน้าเว็บส่งมาเองใช้ได้เฉพาะโหมดพัฒนาในเครื่อง — จากภายนอกต้องยืนยันด้วย id token ของ LINE
    let ext = [("x-forwarded-for", "203.0.113.9")];
    assert_eq!(t.raw("POST", "/api/auth/link-request", None, br#"{"devLineUserId":"Uevil","empCode":"D003"}"#.to_vec(), &ext).await.0, StatusCode::BAD_REQUEST);
    let (s, r) = t.call("POST", "/api/auth/link-request", None, json!({ "devLineUserId": "Unew-1", "empCode": "D003", "lang": "my" })).await;
    assert_eq!((s, r["status"].as_str(), r["name"].as_str()), (StatusCode::OK, Some("pending"), Some("อาทิตย์ (ทิตย์)")));
    let row: (String, Option<i64>, String) = sqlx::query_as("SELECT status, employee_id, claimed_emp_code FROM line_accounts WHERE line_user_id = 'Unew-1'").fetch_one(&t.db).await.unwrap();
    assert_eq!(row, ("pending".into(), None, "D003".into()));

    // webhook: ลายเซ็นผิด → 401 · event ซ้ำ (LINE ส่งใหม่) → ทำครั้งเดียว
    assert_eq!(t.raw("POST", "/api/line/webhook", None, br#"{"events":[]}"#.to_vec(), &[("x-line-signature", "AAAA")]).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.raw("POST", "/api/line/webhook", None, br#"{"events":[]}"#.to_vec(), &[]).await.0, StatusCode::UNAUTHORIZED);
    let user = |id: &str| json!({ "type": "user", "userId": id });
    let text = |eid: &str, rt: &str, src: Value, txt: &str| json!({ "type": "message", "webhookEventId": eid, "replyToken": rt, "source": src, "message": { "type": "text", "text": txt } });

    // ยังไม่รับรอง: เพิ่มเพื่อน/พิมพ์ข้อความ → บอทเงียบ (rich menu แสดงอยู่แล้ว) · กดปุ่มภาษา → จำภาษา ไม่ตอบ
    t.hook(json!([{ "type": "follow", "webhookEventId": "e1", "replyToken": "rt1", "source": user("Unew-1") }, text("e2", "rt2", user("Unew-1"), "สรุป")])).await;
    assert!(t.replies("rt1").await.is_empty() && t.replies("rt2").await.is_empty());
    t.hook(json!([{ "type": "postback", "webhookEventId": "e3", "replyToken": "rt3", "source": user("Unew-1"), "postback": { "data": "lang=lo" } }])).await;
    t.hook(json!([{ "type": "postback", "webhookEventId": "e4", "replyToken": "rt4", "source": user("Unew-1"), "postback": { "data": "lang=xx" } }])).await;
    let lang: String = sqlx::query_scalar("SELECT lang FROM line_prefs WHERE line_user_id = 'Unew-1'").fetch_one(&t.db).await.unwrap();
    assert_eq!(lang, "lo");
    assert!(t.replies("rt3").await.is_empty() && t.replies("rt4").await.is_empty());

    // ผู้ดูแลรับรองแล้ว (หน้าแอดมินอยู่ขั้นถัดไป — จำลองด้วย SQL): พิมพ์ "สรุป" ได้ยอดชั่วโมงเป็นภาษาที่เลือก
    sqlx::query("UPDATE line_accounts SET status = 'verified', employee_id = 3 WHERE line_user_id = 'Unew-1'").execute(&t.db).await.unwrap();
    sqlx::query("INSERT INTO ot_entries(entry_no, employee_id, factory_id, project_id, job_id, work_date, started_at, ended_at, status, reported_minutes, approved_minutes, created_at, updated_at) VALUES
        ('OT-2569-00001', 3, 1, 1, 1, '2026-12-01', 1000, 2000, 'approved', 90, 90, 0, 0), ('OT-2569-00002', 3, 1, 1, 2, '2026-12-02', 3000, 4000, 'pending', 45, NULL, 0, 0)").execute(&t.db).await.unwrap();
    let ev = text("e5", "rt5", user("Unew-1"), "ສະຫຼຸບ");
    t.hook(json!([ev.clone()])).await;
    t.hook(json!([ev])).await;
    let r = t.replies("rt5").await;
    assert_eq!(r.len(), 1);
    assert_eq!(r[0][0]["text"].as_str().unwrap(), tr("lo", "mySummary", &[("a", "1.50"), ("p", "0.75")]));
    t.hook(json!([text("e6", "rt6", user("Unew-1"), "สวัสดีครับ HR")])).await;
    assert!(t.replies("rt6").await.is_empty());
    // ส่งรูปตอนไม่มีงานที่กำลังทำ → แจ้งว่ารูปยังไม่ถูกบันทึก
    t.hook(json!([{ "type": "message", "webhookEventId": "e7", "replyToken": "rt7", "source": user("Unew-1"), "message": { "type": "image", "id": "m1" } }])).await;
    assert_eq!(t.replies("rt7").await[0][0]["text"].as_str().unwrap(), tr("lo", "noCurrent", &[]));

    // เลือกภาษาในหน้าเว็บ → จำตาม LINE ของคนนั้น และ /api/me บอกภาษา
    let d3 = t.login("D003").await;
    assert_eq!(t.call("PUT", "/api/my/lang", Some(&d3), json!({ "lang": "zz" })).await.0, StatusCode::BAD_REQUEST);
    let r = t.call("PUT", "/api/my/lang", Some(&d3), json!({ "lang": "my" })).await.1;
    assert_eq!((r["lang"].as_str(), r["saved"].as_bool()), (Some("my"), Some(true)));
    assert_eq!(t.call("GET", "/api/me", Some(&d3), Value::Null).await.1["lang"].as_str(), Some("my"));
    // บัญชีที่รับรองแล้วขอผูกซ้ำไม่ได้ (กันเปลี่ยนรหัสเอง)
    assert_eq!(t.call("POST", "/api/auth/link-request", None, json!({ "devLineUserId": "Unew-1", "empCode": "D001" })).await.0, StatusCode::BAD_REQUEST);

    // จบงานแล้ว ระบบส่งสรุปกลับทาง LINE ให้คนที่ผูกบัญชี เป็นภาษาที่เลือก
    let (s, e) = t.call("POST", "/api/entries", Some(&d3), json!({ "factoryId": 1, "projectId": 1, "jobId": 1, "beforePhoto": PNG })).await;
    assert_eq!(s, StatusCode::CREATED, "{e}");
    sqlx::query("UPDATE ot_entries SET started_at = started_at - 3600000 WHERE id = $1").bind(e["id"].as_i64()).execute(&t.db).await.unwrap();
    assert_eq!(t.call("POST", &format!("/api/entries/{}/finish", e["id"]), Some(&d3), json!({ "result": "done", "afterPhoto": PNG })).await.0, StatusCode::OK);
    let push: String = sqlx::query_scalar("SELECT payload FROM line_outbox WHERE line_user_id = 'Unew-1'").fetch_one(&t.db).await.unwrap();
    let push: Value = serde_json::from_str(&push).unwrap();
    let msg = push["messages"][0]["text"].as_str().unwrap();
    assert!(msg.contains(e["entry_no"].as_str().unwrap()) && msg.contains("1.00") && msg.contains("JOB 1") && msg.starts_with("✅ စစ်ဆေးရန်"), "{msg}");

    // กลุ่ม: เข้ากลุ่ม → ทักทาย 3 ภาษา + เมนู · เรียกเมนู → ปุ่มเป็นภาษาของคนเรียก ลิงก์ไม่ล็อกภาษา · ข้อความ/รูปอื่น → เงียบ
    let grp = |uid: &str| json!({ "type": "group", "groupId": "Cg1", "userId": uid });
    t.hook(json!([{ "type": "join", "webhookEventId": "g1", "replyToken": "grt1", "source": { "type": "group", "groupId": "Cg1" } }])).await;
    let j = t.replies("grt1").await;
    assert_eq!((j[0].as_array().unwrap().len(), j[0][1]["type"].as_str()), (2, Some("template")));
    assert!(j[0][0]["text"].as_str().unwrap().contains("ສະບາຍດີ"));
    t.hook(json!([text("g2", "grt2", grp("Unew-1"), "မီနူး"), text("g3", "grt3", grp("Unew-1"), "ใครว่างบ้าง"),
        { "type": "message", "webhookEventId": "g4", "replyToken": "grt4", "source": grp("Unew-1"), "message": { "type": "image", "id": "m2" } }])).await;
    let m = t.replies("grt2").await;
    assert_eq!(m[0][0]["template"]["actions"][0]["label"].as_str().unwrap(), tr("my", "btnStart", &[]));
    assert_eq!(m[0][0]["template"]["actions"][0]["uri"].as_str(), Some("https://ot.example/liff/?p=start"));
    assert!(t.replies("grt3").await.is_empty() && t.replies("grt4").await.is_empty());
    // ถูกแท็กพร้อมถามชั่วโมง → ไม่เปิดเผยในกลุ่ม
    let mut tagged = text("g5", "grt5", grp("Unew-1"), "@bot สรุป");
    tagged["message"]["mention"] = json!({ "mentionees": [{ "isSelf": true }] });
    t.hook(json!([tagged])).await;
    assert_eq!(t.replies("grt5").await[0][0]["text"].as_str().unwrap(), tr("my", "groupPrivate", &[]));
    t.hook(json!([{ "type": "leave", "webhookEventId": "g6", "source": { "type": "group", "groupId": "Cg1" } }])).await;
    let (active, typ): (bool, String) = sqlx::query_as("SELECT active, chat_type FROM line_groups WHERE chat_id = 'Cg1'").fetch_one(&t.db).await.unwrap();
    assert_eq!((active, typ.as_str()), (false, "group"));
    t.done().await;
}

// ---------- ขั้นที่ 3: หัวหน้า / ผู้บริหาร / ผู้ดูแลระบบ ----------
const XLSX: &[u8] = include_bytes!("../fixtures/employees-sample.xlsx");

impl T {
    /// เพิ่มผู้ดูแล (A001) และผู้บริหาร (E001) ให้การทดสอบขั้นที่ 3
    async fn seed_managers(&self) {
        sqlx::raw_sql("INSERT INTO employees(id, emp_code, first_th, role, created_at, updated_at) VALUES (7, 'A001', 'แอดมิน', 'admin', 0, 0), (8, 'E001', 'ผู้บริหาร', 'executive', 0, 0)").execute(&self.db).await.unwrap();
    }
    /// แทรกรายการ OT ตรง ๆ (ข้ามขั้นตอนถ่ายรูป) — เวลาเป็น ชช:นน ของวันที่ระบุตามเวลาไทย
    #[allow(clippy::too_many_arguments)]
    async fn entry(&self, id: i64, emp: i64, factory: i64, job: i64, date: &str, from: &str, to: Option<&str>, status: &str, reported: Option<i32>, approved: Option<i32>) {
        let ms = |h: &str| crate::otcalc::bkk_to_ms(date, h).unwrap();
        sqlx::query("INSERT INTO ot_entries(id, entry_no, employee_id, factory_id, project_id, job_id, work_date, planned_end, started_at, ended_at, status, reported_minutes, approved_minutes, locked, created_at, updated_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, '19:00', $8, $9, $10, $11, $12, $13, 0, 0)")
            .bind(id).bind(format!("OT-2569-{id:05}")).bind(emp).bind(factory).bind(factory).bind(job).bind(date).bind(ms(from)).bind(to.map(ms)).bind(status).bind(reported).bind(approved)
            .bind(status == "approved" || status == "rejected").execute(&self.db).await.unwrap();
    }
    async fn status_of(&self, id: i64) -> (String, Option<i32>, Option<i32>, bool) {
        sqlx::query_as("SELECT status, reported_minutes, approved_minutes, locked FROM ot_entries WHERE id = $1").bind(id).fetch_one(&self.db).await.unwrap()
    }
}

#[tokio::test]
async fn supervisor_review_decide_and_set_times() {
    db_test!(t);
    t.seed_managers().await;
    let day = "2026-12-01";
    t.entry(101, 1, 1, 1, day, "17:00", Some("18:30"), "pending", Some(90), None).await;
    t.entry(102, 1, 1, 2, day, "19:00", Some("20:00"), "pending", Some(60), None).await;
    t.entry(103, 4, 1, 1, day, "17:00", Some("18:00"), "pending", Some(60), None).await; // OT ของหัวหน้าโรงงาน 1 เอง
    t.entry(104, 2, 1, 1, day, "17:00", Some("18:00"), "pending", Some(60), None).await;
    t.entry(105, 3, 2, 3, day, "17:00", Some("18:00"), "pending", Some(60), None).await; // โรงงาน 2
    t.entry(106, 2, 1, 2, "2026-12-03", "17:00", None, "working", None, None).await; // ลืมกดจบ (เลยเวลาแผนมาหลายวัน)
    let (emp, sup1, sup2, admin, exec) = (t.login("D001").await, t.login("D101").await, t.login("D102").await, t.login("A001").await, t.login("E001").await);
    let decide = |id: i64, tok: String, body: Value| { let t = &t; async move { t.call("POST", &format!("/api/entries/{id}/decide"), Some(&tok), body).await } };

    // คิวตรวจ: พนักงานเข้าไม่ได้ · หัวหน้าเห็นเฉพาะโรงงานที่รับผิดชอบ · ผู้ดูแลเห็นทุกโรงงาน
    assert_eq!(t.call("GET", "/api/review/queue", Some(&emp), Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(t.call("GET", "/api/review/queue", None, Value::Null).await.0, StatusCode::UNAUTHORIZED);
    let ids = |v: &Value| { let mut a: Vec<i64> = v.as_array().unwrap().iter().map(|e| e["id"].as_i64().unwrap()).collect(); a.sort(); a };
    let q1 = t.call("GET", "/api/review/queue", Some(&sup1), Value::Null).await.1;
    assert_eq!(ids(&q1), [101, 102, 103, 104]);
    assert_eq!((q1[0]["employee_name"].as_str().is_some(), q1[0]["status_th"].as_str(), q1[0]["issues"][0].as_str()), (true, Some("รอตรวจ"), Some("รูปไม่ครบ")));
    assert_eq!(ids(&t.call("GET", "/api/review/queue", Some(&sup2), Value::Null).await.1), [105]);
    assert_eq!(ids(&t.call("GET", "/api/review/queue", Some(&admin), Value::Null).await.1), [101, 102, 103, 104, 105]);
    assert_eq!(t.call("GET", "/api/review/queue?status=nope", Some(&sup1), Value::Null).await.0, StatusCode::BAD_REQUEST);
    // เปิดคิวแล้วรายการที่ลืมกดจบถูกติดธงให้ตรวจ (ไม่เติมเวลาเลิกให้เอง)
    let all = t.call("GET", "/api/review/queue?status=all", Some(&sup1), Value::Null).await.1;
    let forgot = all.as_array().unwrap().iter().find(|e| e["id"] == 106).unwrap();
    assert_eq!((forgot["needs_review"].as_bool(), forgot["ended_at"].is_null()), (Some(true), true));
    assert!(forgot["review_reason"].as_str().unwrap().starts_with("ลืมจบงาน"));

    // สิทธิ์ตัดสิน: พนักงาน/ผู้บริหาร/หัวหน้าโรงงานอื่น ทำไม่ได้ · ห้ามอนุมัติ OT ของตนเอง
    for tok in [&emp, &exec, &sup2] {
        assert_eq!(decide(101, tok.clone(), json!({ "action": "approve" })).await.0, StatusCode::FORBIDDEN);
    }
    let (s, v) = decide(103, sup1.clone(), json!({ "action": "approve" })).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::FORBIDDEN, Some("ห้ามอนุมัติ OT ของตนเอง")));
    assert_eq!(decide(103, admin.clone(), json!({ "action": "approve" })).await.0, StatusCode::OK);
    assert_eq!(decide(999, sup1.clone(), json!({ "action": "approve" })).await.0, StatusCode::NOT_FOUND);
    assert_eq!(decide(101, sup1.clone(), json!({ "action": "dance" })).await.0, StatusCode::BAD_REQUEST);

    // ตั้งเวลาใหม่ก่อนอนุมัติ: ต้องมีเหตุผล ห้ามทับซ้อนรายการอื่นของคนเดียวกัน แล้วคำนวณนาทีใหม่
    let ms = |h: &str| crate::otcalc::bkk_to_ms(day, h).unwrap();
    let set = |id: i64, tok: String, body: Value| { let t = &t; async move { t.call("POST", &format!("/api/entries/{id}/set-times"), Some(&tok), body).await } };
    assert_eq!(set(101, sup1.clone(), json!({ "endedAt": ms("18:00") })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(set(101, sup1.clone(), json!({ "endedAt": ms("19:30"), "reason": "ดูกล้อง" })).await.0, StatusCode::CONFLICT);
    assert_eq!(set(101, sup1.clone(), json!({ "endedAt": ms("16:00"), "reason": "ดูกล้อง" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(set(101, sup2.clone(), json!({ "endedAt": ms("18:00"), "reason": "x" })).await.0, StatusCode::FORBIDDEN);
    assert_eq!(set(101, sup1.clone(), json!({ "endedAt": ms("18:00"), "reason": "ดูกล้องแล้วเลิก 18.00" })).await.0, StatusCode::OK);
    assert_eq!(t.status_of(101).await, ("pending".into(), Some(60), None, false));

    // อนุมัติ → ล็อก ชั่วโมงอนุมัติ = ชั่วโมงที่รายงาน · ตัดสินซ้ำไม่ได้ · แก้เวลารายการที่ล็อกแล้วไม่ได้
    assert_eq!(decide(101, sup1.clone(), json!({ "action": "approve" })).await.0, StatusCode::OK);
    assert_eq!(t.status_of(101).await, ("approved".into(), Some(60), Some(60), true));
    assert_eq!(decide(101, sup1.clone(), json!({ "action": "reject", "reason": "x" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(set(101, sup1.clone(), json!({ "endedAt": ms("18:15"), "reason": "x" })).await.0, StatusCode::BAD_REQUEST);
    // ปรับชั่วโมง: ต้องมีเหตุผลและจำนวนนาทีที่ถูกต้อง
    assert_eq!(decide(102, sup1.clone(), json!({ "action": "adjust", "approvedMinutes": 30 })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(decide(102, sup1.clone(), json!({ "action": "adjust", "approvedMinutes": -5, "reason": "x" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(decide(102, sup1.clone(), json!({ "action": "adjust", "approvedMinutes": 30, "reason": "ทำจริงครึ่งชั่วโมง" })).await.0, StatusCode::OK);
    assert_eq!(t.status_of(102).await, ("approved".into(), Some(60), Some(30), true));
    // ส่งกลับ/ไม่อนุมัติ ต้องมีเหตุผล
    assert_eq!(decide(104, sup1.clone(), json!({ "action": "return", "reason": " " })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(decide(104, sup1.clone(), json!({ "action": "return", "reason": "รูปไม่ชัด" })).await.0, StatusCode::OK);
    assert_eq!(t.status_of(104).await, ("returned".into(), Some(60), None, false));
    assert_eq!(decide(105, sup2.clone(), json!({ "action": "reject", "reason": "ไม่ได้รับมอบหมาย" })).await.0, StatusCode::OK);
    assert_eq!(t.status_of(105).await, ("rejected".into(), Some(60), None, true));
    // ปลดล็อก: เฉพาะผู้ดูแล และต้องมีเหตุผล → กลับไปให้แก้ ชั่วโมงอนุมัติถูกล้าง
    assert_eq!(decide(101, sup1.clone(), json!({ "action": "reopen", "reason": "x" })).await.0, StatusCode::FORBIDDEN);
    assert_eq!(decide(101, admin.clone(), json!({ "action": "reopen" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(decide(101, admin.clone(), json!({ "action": "reopen", "reason": "อนุมัติผิดรายการ" })).await.0, StatusCode::OK);
    assert_eq!(t.status_of(101).await, ("returned".into(), Some(60), None, false));

    // ประวัติเก็บครบทุกการเปลี่ยน พร้อมนาทีเดิม/ใหม่ · พนักงานเห็นประวัติของรายการตัวเอง
    let hist: Vec<(String, Option<i32>, Option<i32>)> = sqlx::query_as("SELECT action, old_minutes, new_minutes FROM approvals WHERE entry_id = 101 ORDER BY id").fetch_all(&t.db).await.unwrap();
    assert_eq!(hist, [("set_times".to_string(), Some(90), None), ("approve".to_string(), Some(60), Some(60)), ("reopen".to_string(), Some(60), None)]);
    let mine = t.call("GET", "/api/entries/102", Some(&emp), Value::Null).await.1;
    assert_eq!((mine["hours_approved"].as_str(), mine["history"][0]["reason"].as_str()), (Some("0.50"), Some("ทำจริงครึ่งชั่วโมง")));
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action LIKE 'ot.%'").fetch_one(&t.db).await.unwrap();
    assert_eq!(n, 7);
    t.done().await;
}

#[tokio::test]
async fn two_supervisors_deciding_at_once_decide_only_once() {
    db_test!(t);
    t.seed_managers().await;
    t.entry(201, 1, 1, 1, "2026-12-01", "17:00", Some("18:00"), "pending", Some(60), None).await;
    let (sup1, admin) = (t.login("D101").await, t.login("A001").await);
    let (a, b) = tokio::join!(
        t.call("POST", "/api/entries/201/decide", Some(&sup1), json!({ "action": "approve" })),
        t.call("POST", "/api/entries/201/decide", Some(&admin), json!({ "action": "reject", "reason": "ซ้ำ" })),
    );
    let mut codes = [a.0.as_u16(), b.0.as_u16()];
    codes.sort();
    assert_eq!(codes, [200, 400]);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM approvals WHERE entry_id = 201").fetch_one(&t.db).await.unwrap();
    assert_eq!(n, 1);
    t.done().await;
}

#[tokio::test]
async fn executive_dashboard_totals_and_csv() {
    db_test!(t);
    t.seed_managers().await;
    sqlx::raw_sql("UPDATE employees SET branch = 'สำนักงานใหญ่', last_th = 'ใจดี' WHERE id = 3; UPDATE employees SET is_demo = TRUE WHERE id = 2").execute(&t.db).await.unwrap();
    t.entry(301, 3, 1, 1, "2026-12-01", "17:00", Some("18:30"), "approved", Some(90), Some(90)).await;
    t.entry(302, 3, 1, 2, "2026-12-02", "17:00", Some("17:45"), "pending", Some(45), None).await;
    t.entry(303, 1, 2, 3, "2026-12-02", "17:00", Some("18:00"), "approved", Some(60), Some(60)).await;
    t.entry(304, 1, 1, 1, "2026-12-08", "17:00", Some("18:00"), "rejected", Some(60), None).await;
    t.entry(305, 2, 1, 1, "2026-12-08", "17:00", Some("19:00"), "approved", Some(120), Some(120)).await; // พนักงานสาธิต
    sqlx::query("UPDATE jobs SET name = '=ตัดหญ้า, \"หน้าโรงงาน\"' WHERE id = 1").execute(&t.db).await.unwrap();
    let (emp, sup, exec) = (t.login("D001").await, t.login("D101").await, t.login("E001").await);
    for tok in [&emp, &sup] {
        assert_eq!(t.call("GET", "/api/dashboard", Some(tok), Value::Null).await.0, StatusCode::FORBIDDEN);
        assert_eq!(t.raw("GET", "/api/export.csv", Some(tok), vec![], &[]).await.0, StatusCode::FORBIDDEN);
    }

    // ยอดรวมทุกมุมมองมาจากชุดเดียวกัน: อนุมัติ 90+60 = 150 นาที, รอตรวจ 45 (ไม่นับพนักงานสาธิตและรายการที่ไม่อนุมัติ)
    let (s, d) = t.call("GET", "/api/dashboard?includeDemo=0", Some(&exec), Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{d}");
    let sum = &d["summary"];
    assert_eq!((sum["approvedMinutes"].as_i64(), sum["approvedHours"].as_str(), sum["pendingMinutes"].as_i64(), sum["pendingCount"].as_i64(), sum["employees"].as_i64(), sum["entries"].as_i64()),
        (Some(150), Some("2.50"), Some(45), Some(1), Some(2), Some(4)));
    let total = |k: &str| d[k].as_array().unwrap().iter().map(|g| g["approvedMinutes"].as_i64().unwrap()).sum::<i64>();
    for view in ["byFactory", "byJob", "byEmployee", "byDate", "byWeek", "byMonth"] {
        assert_eq!(total(view), 150, "{view}");
    }
    let f1 = d["byFactory"].as_array().unwrap().iter().find(|g| g["key"] == 1).unwrap();
    assert_eq!((f1["name"].as_str(), f1["approvedMinutes"].as_i64(), f1["pendingMinutes"].as_i64(), f1["count"].as_i64()), (Some("โรงงาน 1"), Some(90), Some(45), Some(3)));
    assert_eq!(d["byDate"].as_array().unwrap().iter().map(|g| g["key"].as_str().unwrap()).collect::<Vec<_>>(), ["2026-12-01", "2026-12-02", "2026-12-08"]);
    assert_eq!(d["byWeek"].as_array().unwrap().iter().map(|g| g["key"].as_str().unwrap()).collect::<Vec<_>>(), ["2026-W49", "2026-W50"]);
    assert_eq!(d["byMonth"][0]["key"].as_str(), Some("2026-12"));
    let e3 = d["byEmployee"].as_array().unwrap().iter().find(|g| g["emp_code"] == "D003").unwrap();
    assert_eq!((e3["name"].as_str(), e3["days"].as_i64(), e3["jobs"].as_array().unwrap().len(), e3["factories"][0].as_str()), (Some("อาทิตย์ ใจดี"), Some(2), 2, Some("โรงงาน 1")));
    let m = &d["matrixEmployeeDate"];
    let r3 = m["rows"].as_array().unwrap().iter().find(|r| r["emp_code"] == "D003").unwrap();
    assert_eq!((m["dates"].as_array().unwrap().len(), r3["cells"]["2026-12-01"]["approved"].as_i64(), r3["cells"]["2026-12-02"]["pending"].as_i64(), r3["approved"].as_i64()), (3, Some(90), Some(45), Some(90)));
    assert_eq!(d["issues"].as_array().unwrap().len(), 4); // ทุกรายการไม่มีรูป → "รูปไม่ครบ"

    // ตัวกรอง: โรงงาน, ช่วงวันที่, สถานะ, พนักงานสาธิต (ค่าเริ่มต้น = รวม)
    let approved = |q: &str| { let t = &t; let exec = exec.clone(); let q = q.to_string(); async move { t.call("GET", &format!("/api/dashboard?{q}"), Some(&exec), Value::Null).await.1["summary"]["approvedMinutes"].as_i64() } };
    assert_eq!(approved("factoryId=2").await, Some(60));
    assert_eq!(approved("dateFrom=2026-12-02&dateTo=2026-12-07").await, Some(60));
    assert_eq!(approved("status=pending").await, Some(0));
    assert_eq!(approved("").await, Some(270));
    assert_eq!(approved("branch=%E0%B8%AA%E0%B8%B3%E0%B8%99%E0%B8%B1%E0%B8%81%E0%B8%87%E0%B8%B2%E0%B8%99%E0%B9%83%E0%B8%AB%E0%B8%8D%E0%B9%88").await, Some(90));
    assert_eq!(approved("employeeId=1&factoryId=").await, Some(60));
    assert_eq!(t.call("GET", "/api/dashboard?dateFrom=1/12/2569", Some(&exec), Value::Null).await.0, StatusCode::BAD_REQUEST);
    let opt = t.call("GET", "/api/dashboard/options", Some(&exec), Value::Null).await.1;
    assert_eq!((opt["factories"].as_array().unwrap().len(), opt["projects"].as_array().unwrap().len(), opt["branches"][0].as_str(), opt["statuses"]["approved"].as_str()), (2, 2, Some("สำนักงานใหญ่"), Some("อนุมัติแล้ว")));

    // CSV: มี BOM, บรรทัดหัวบอกตัวกรอง, วันที่ พ.ศ., กันสูตร Excel และครอบเครื่องหมายคำพูด
    let (s, bytes) = t.raw("GET", "/api/export.csv?includeDemo=0&dateFrom=2026-12-01&dateTo=2026-12-01", Some(&exec), vec![], &[]).await;
    assert_eq!(s, StatusCode::OK);
    let csv = String::from_utf8(bytes).unwrap();
    let lines: Vec<&str> = csv.trim_start_matches('\u{feff}').split("\r\n").collect();
    assert!(csv.starts_with('\u{feff}') && lines[0].starts_with("# ช่วงวันที่ 2026-12-01 ถึง 2026-12-01") && lines[1].starts_with("เลขที่,วันที่,รหัสพนักงาน"), "{csv}");
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[2], "OT-2569-00301,1 ธ.ค. 2569,D003,อาทิตย์ ใจดี,คลังสินค้า,สำนักงานใหญ่,โรงงาน 1,ดูแลสถานที่ F1,\"JOB 1 =ตัดหญ้า, \"\"หน้าโรงงาน\"\"\",17.00 น.,18.30 น.,90,1.50,90,1.50,อนุมัติแล้ว,,รูปไม่ครบ");
    t.done().await;
}

#[tokio::test]
async fn admin_manages_people_line_projects_and_import() {
    db_test!(t);
    t.seed_managers().await;
    let (emp, sup, exec, admin) = (t.login("D001").await, t.login("D101").await, t.login("E001").await, t.login("A001").await);
    // ทุกเส้นทางของผู้ดูแล: คนอื่นเข้าไม่ได้ (รวมถึงผู้บริหาร) และต้องล็อกอิน
    for path in ["/api/admin/employees", "/api/admin/line-accounts", "/api/admin/line-groups", "/api/admin/audit", "/api/admin/settings"] {
        for tok in [&emp, &sup, &exec] {
            assert_eq!(t.call("GET", path, Some(tok), Value::Null).await.0, StatusCode::FORBIDDEN, "{path}");
        }
        assert_eq!(t.call("GET", path, None, Value::Null).await.0, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(t.call("GET", path, Some(&admin), Value::Null).await.0, StatusCode::OK, "{path}");
    }

    // พนักงาน: ตั้งบทบาท + โรงงานที่รับผิดชอบ · ปิดบัญชีแล้ว session เดิมใช้ไม่ได้ทันที · ผู้ดูแลล็อกตัวเองออกไม่ได้
    let put = |path: String, body: Value| { let t = &t; let admin = admin.clone(); async move { t.call("PUT", &path, Some(&admin), body).await } };
    assert_eq!(put("/api/admin/employees/2".into(), json!({ "role": "boss" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put("/api/admin/employees/2".into(), json!({ "factoryIds": [1, 99] })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put("/api/admin/employees/999".into(), json!({ "role": "employee" })).await.0, StatusCode::NOT_FOUND);
    assert_eq!(put("/api/admin/employees/2".into(), json!({ "role": "supervisor", "factoryIds": [2, "1", 2] })).await.0, StatusCode::OK);
    let d2 = t.login("D002").await;
    let me = t.call("GET", "/api/me", Some(&d2), Value::Null).await.1;
    assert_eq!((me["role"].as_str(), me["supervisorFactories"].clone()), (Some("supervisor"), json!([1, 2])));
    let list = t.call("GET", "/api/admin/employees", Some(&admin), Value::Null).await.1;
    let row = list.as_array().unwrap().iter().find(|e| e["emp_code"] == "D002").unwrap();
    assert_eq!((row["factory_ids"].clone(), row["line_status"].is_null()), (json!([1, 2]), true));
    assert_eq!(put("/api/admin/employees/2".into(), json!({ "active": false })).await.0, StatusCode::OK);
    assert_eq!(t.call("GET", "/api/me", Some(&d2), Value::Null).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(put("/api/admin/employees/7".into(), json!({ "role": "employee" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put("/api/admin/employees/7".into(), json!({ "active": false })).await.0, StatusCode::BAD_REQUEST);

    // บัญชี LINE: รับรองตามรหัสที่ขอ → ล็อกอินผ่าน LIFF ได้ · พนักงานหนึ่งคนผูกได้บัญชีเดียว · ปฏิเสธได้
    for (uid, code) in [("Ua", "D003"), ("Ub", "D003"), ("Uc", "D001")] {
        assert_eq!(t.call("POST", "/api/auth/link-request", None, json!({ "devLineUserId": uid, "empCode": code, "displayName": uid })).await.0, StatusCode::OK);
    }
    let accounts = t.call("GET", "/api/admin/line-accounts", Some(&admin), Value::Null).await.1;
    let id_of = |uid: &str| accounts.as_array().unwrap().iter().find(|a| a["line_user_id"] == uid).unwrap()["id"].as_i64().unwrap();
    assert_eq!((accounts.as_array().unwrap().len(), accounts[0]["status"].as_str(), accounts[0]["claimed_first_th"].is_string()), (3, Some("pending"), true));
    let verify = |id: i64, body: Value| { let t = &t; let admin = admin.clone(); async move { t.call("POST", &format!("/api/admin/line-accounts/{id}/verify"), Some(&admin), body).await } };
    assert_eq!(t.call("POST", &format!("/api/admin/line-accounts/{}/verify", id_of("Ua")), Some(&sup), json!({})).await.0, StatusCode::FORBIDDEN);
    assert_eq!(verify(9999, json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(verify(id_of("Ua"), json!({ "empCode": "NOPE" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(verify(id_of("Ua"), json!({})).await.0, StatusCode::OK);
    let (s, v) = verify(id_of("Ub"), json!({})).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("พนักงานนี้ผูกกับบัญชี LINE อื่นแล้ว")));
    assert_eq!(verify(id_of("Ub"), json!({ "action": "reject", "note": "ขอซ้ำ" })).await.0, StatusCode::OK);
    assert_eq!(verify(id_of("Uc"), json!({ "empCode": "D002" })).await.0, StatusCode::BAD_REQUEST); // D002 ถูกปิดบัญชีแล้ว
    let rows: Vec<(String, String, Option<i64>)> = sqlx::query_as("SELECT line_user_id, status, employee_id FROM line_accounts ORDER BY line_user_id").fetch_all(&t.db).await.unwrap();
    assert_eq!(rows, [("Ua".to_string(), "verified".to_string(), Some(3)), ("Ub".to_string(), "rejected".to_string(), None), ("Uc".to_string(), "pending".to_string(), None)]);

    // กลุ่ม LINE: ผูกกับโรงงาน + ตั้งชื่อ
    t.hook(json!([{ "type": "join", "webhookEventId": "j1", "replyToken": "jr1", "source": { "type": "group", "groupId": "Cg9" } }])).await;
    let gid = t.call("GET", "/api/admin/line-groups", Some(&admin), Value::Null).await.1[0]["id"].as_i64().unwrap();
    assert_eq!(put(format!("/api/admin/line-groups/{gid}"), json!({ "factoryId": 99 })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put(format!("/api/admin/line-groups/{gid}"), json!({ "factoryId": "2", "name": " กลุ่มโกดัง " })).await.0, StatusCode::OK);
    let g = &t.call("GET", "/api/admin/line-groups", Some(&admin), Value::Null).await.1[0];
    assert_eq!((g["factory_name"].as_str(), g["name"].as_str()), (Some("โรงงาน 2"), Some("กลุ่มโกดัง")));

    // โรงงาน / พื้นที่ / โครงการ / JOB
    let post = |path: String, body: Value| { let t = &t; let admin = admin.clone(); async move { t.call("POST", &path, Some(&admin), body).await } };
    assert_eq!(post("/api/admin/factories".into(), json!({ "code": "F3" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(post("/api/admin/factories".into(), json!({ "code": "F1", "name": "ซ้ำ" })).await.0, StatusCode::CONFLICT);
    let (s, f3) = post("/api/admin/factories".into(), json!({ "code": "F3", "name": "โรงงาน 3" })).await;
    assert_eq!(s, StatusCode::CREATED, "{f3}");
    let f3 = f3["id"].as_i64().unwrap();
    assert_eq!(post(format!("/api/admin/factories/{f3}/areas"), json!({ "name": "ลานจอด" })).await.0, StatusCode::CREATED);
    assert_eq!(post("/api/admin/factories/999/areas".into(), json!({ "name": "x" })).await.0, StatusCode::NOT_FOUND);
    assert_eq!(post("/api/admin/projects".into(), json!({ "name": "งานใหม่", "factoryId": f3, "plannedStart": "25:00" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(post("/api/admin/projects".into(), json!({ "name": "งานใหม่", "factoryId": f3, "plannedEndOptions": "18:30,xx" })).await.0, StatusCode::BAD_REQUEST);
    let (s, p) = post("/api/admin/projects".into(), json!({ "name": "งานใหม่", "plannedEndOptions": "18:30, 20:00" })).await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
    let pid = p["id"].as_i64().unwrap();
    let proj = |pid: i64| { let t = &t; async move { sqlx::query_as::<_, (Option<i64>, bool, String, String, bool)>("SELECT factory_id, is_template, planned_end_options, break_mode, active FROM projects WHERE id = $1").bind(pid).fetch_one(&t.db).await.unwrap() } };
    assert_eq!(proj(pid).await, (None, true, "18:30,20:00".to_string(), "reported".to_string(), true)); // ไม่ระบุโรงงาน = แม่แบบ
    assert_eq!(put(format!("/api/admin/projects/{pid}"), json!({ "breakMode": "sometimes" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put(format!("/api/admin/projects/{pid}"), json!({ "factoryId": f3, "breakMode": "none", "otWindowStart": "17:00" })).await.0, StatusCode::OK);
    assert_eq!(proj(pid).await, (Some(f3), false, "18:30,20:00".to_string(), "none".to_string(), true));
    assert_eq!(put(format!("/api/admin/projects/{pid}"), json!({ "active": false })).await.0, StatusCode::OK); // ไม่ส่ง factoryId = คงโรงงานเดิม
    assert_eq!(proj(pid).await, (Some(f3), false, "18:30,20:00".to_string(), "none".to_string(), false));
    assert_eq!(put("/api/admin/projects/999".into(), json!({ "name": "x" })).await.0, StatusCode::NOT_FOUND);
    let (s, j1) = post(format!("/api/admin/projects/{pid}/jobs"), json!({ "name": "ล้างพื้น" })).await;
    let (_, j2) = post(format!("/api/admin/projects/{pid}/jobs"), json!({ "name": "เก็บขยะ", "caution": "ใส่ถุงมือ" })).await;
    assert_eq!(s, StatusCode::CREATED, "{j1}");
    assert_eq!(post(format!("/api/admin/projects/{pid}/jobs"), json!({ "name": "ซ้ำ", "seqNo": 2 })).await.0, StatusCode::CONFLICT);
    assert_eq!(post(format!("/api/admin/projects/{pid}/jobs"), json!({ "detail": "ไม่มีชื่อ" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(put(format!("/api/admin/jobs/{}", j2["id"]), json!({ "name": "เก็บขยะรอบโรงงาน", "active": false })).await.0, StatusCode::OK);
    let jobs: Vec<(i32, String, bool, Option<String>)> = sqlx::query_as("SELECT seq_no, name, active, caution FROM jobs WHERE project_id = $1 ORDER BY seq_no").bind(pid).fetch_all(&t.db).await.unwrap();
    assert_eq!(jobs, [(1, "ล้างพื้น".to_string(), true, None), (2, "เก็บขยะรอบโรงงาน".to_string(), false, Some("ใส่ถุงมือ".to_string()))]);

    // ค่าตั้งค่า + ประวัติการใช้งาน
    assert_eq!(put("/api/admin/settings".into(), json!({ "richmenu_live": "1", "grace": 180 })).await.0, StatusCode::OK);
    assert_eq!(put("/api/admin/settings".into(), json!([1])).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(t.call("GET", "/api/admin/settings", Some(&admin), Value::Null).await.1, json!([{ "key": "grace", "value": "180" }, { "key": "richmenu_live", "value": "1" }]));
    let log = t.call("GET", "/api/admin/audit", Some(&admin), Value::Null).await.1;
    assert_eq!((log[0]["action"].as_str(), log[0]["emp_code"].as_str()), (Some("admin.settings.update"), Some("A001")));

    // นำเข้ารายชื่อจาก Excel: ดูตัวอย่างก่อน (ต้องเป็นผู้ดูแล) แล้วยืนยัน — นำเข้าซ้ำไม่เพิ่มซ้ำ
    for tok in [Some(&emp), Some(&exec), None] {
        let want = if tok.is_some() { StatusCode::FORBIDDEN } else { StatusCode::UNAUTHORIZED };
        assert_eq!(t.raw("POST", "/api/admin/import/preview", tok.map(|s| s.as_str()), XLSX.to_vec(), &[]).await.0, want);
        assert_eq!(t.raw("POST", "/api/admin/import/commit", tok.map(|s| s.as_str()), XLSX.to_vec(), &[]).await.0, want);
    }
    assert_eq!(t.raw("POST", "/api/admin/import/preview", Some(&admin), b"not excel".to_vec(), &[]).await.0, StatusCode::BAD_REQUEST);
    let (s, b) = t.raw("POST", "/api/admin/import/preview", Some(&admin), XLSX.to_vec(), &[]).await;
    let pv: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!((s, pv["summary"].clone()), (StatusCode::OK, json!({ "total": 4, "new": 2, "changed": 0, "same": 0, "invalid": 2 })), "{pv}");
    let r = pv["rows"].as_array().unwrap().iter().find(|r| r["emp_code"] == "00123").unwrap();
    assert_eq!((r["action"].as_str(), r["start_date"].as_str()), (Some("เพิ่มใหม่"), Some("2020-01-05")));
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM employees").fetch_one(&t.db).await.unwrap();
    let commit = || { let t = &t; let admin = admin.clone(); async move { let (s, b) = t.raw("POST", "/api/admin/import/commit?filename=employees.xlsx", Some(&admin), XLSX.to_vec(), &[]).await; (s, serde_json::from_slice::<Value>(&b).unwrap()) } };
    let (s, c1) = commit().await;
    assert_eq!((s, c1["inserted"].as_i64(), c1["updated"].as_i64(), c1["skipped"].as_i64()), (StatusCode::OK, Some(2), Some(0), Some(2)), "{c1}");
    let (_, c2) = commit().await;
    assert_eq!((c2["inserted"].as_i64(), c2["updated"].as_i64(), c2["summary"]["same"].as_i64()), (Some(0), Some(0), Some(2)));
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM employees").fetch_one(&t.db).await.unwrap();
    assert_eq!(after - before, 2);
    // แก้ชื่อในระบบแล้วนำเข้าอีกรอบ → ไฟล์เป็นตัวตั้ง อัปเดตกลับ · บทบาทที่ตั้งไว้ไม่ถูกแตะ
    sqlx::query("UPDATE employees SET nickname = 'ชื่อเก่า', role = 'supervisor' WHERE emp_code = '00123'").execute(&t.db).await.unwrap();
    let (_, c3) = commit().await;
    assert_eq!((c3["updated"].as_i64(), c3["summary"]["changed"].as_i64()), (Some(1), Some(1)));
    let (nick, role): (Option<String>, String) = sqlx::query_as("SELECT nickname, role FROM employees WHERE emp_code = '00123'").fetch_one(&t.db).await.unwrap();
    assert_eq!((nick.as_deref() != Some("ชื่อเก่า"), role.as_str()), (true, "supervisor"));
    // พนักงานที่นำเข้ามาผูกบัญชีด้วยรหัสได้เลย
    assert_eq!(t.call("POST", "/api/auth/emp-lookup", None, json!({ "empCode": "00123" })).await.1["found"].as_bool(), Some(true));
    let batches: Vec<(Option<String>, i32)> = sqlx::query_as("SELECT filename, inserted FROM import_batches ORDER BY id").fetch_all(&t.db).await.unwrap();
    assert_eq!((batches.len(), batches[0].clone()), (3, (Some("employees.xlsx".to_string()), 2)));
    t.done().await;
}
