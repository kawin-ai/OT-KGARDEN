-- ข้อมูลสาธิตสำหรับทดลองหน้าเว็บในเครื่อง (ทุกคนเป็น is_demo) — ใช้กับฐานข้อมูลว่างเท่านั้น ห้ามใช้กับข้อมูลจริง
DO $$ BEGIN IF EXISTS (SELECT 1 FROM employees) THEN RAISE EXCEPTION 'ฐานข้อมูลมีพนักงานแล้ว ไม่ใส่ข้อมูลสาธิตซ้ำ'; END IF; END $$;
CREATE FUNCTION pg_temp.ms(d text, t text) RETURNS bigint AS $$ SELECT (extract(epoch FROM (d || ' ' || t || '+07')::timestamptz) * 1000)::bigint $$ LANGUAGE sql;
INSERT INTO factories(id, code, name) VALUES (1, 'PRANON', 'โรงงานปราณบุรี'), (2, 'SARABURI', 'โรงงานสระบุรี');
INSERT INTO areas(id, factory_id, name) VALUES (1, 1, 'ลานหล่อคอนกรีต'), (2, 1, 'โกดังสินค้า'), (3, 2, 'ลานเหล็ก');
INSERT INTO projects(id, factory_id, name, date_start, date_end, ot_window_start, is_template) VALUES
  (1, 1, 'ดูแลพื้นที่โรงงานปราณบุรี', '2026-12-01', '2026-12-31', '17:00', FALSE),
  (2, 2, 'ดูแลพื้นที่โรงงานสระบุรี', '2026-12-01', '2026-12-31', '17:00', FALSE),
  (3, NULL, 'แม่แบบงานดูแลพื้นที่', NULL, NULL, NULL, TRUE);
INSERT INTO jobs(id, project_id, seq_no, name, detail, caution, sort_order) VALUES
  (1, 1, 1, 'ตัดหญ้ารอบโรงงาน', 'ตัดหญ้าแนวรั้วด้านหน้าและข้างโกดัง', 'สวมแว่นและรองเท้านิรภัย', 1),
  (2, 1, 2, 'ทาสีรั้ว', 'ทาสีรองพื้นและสีจริงแนวรั้วทิศเหนือ', NULL, 2),
  (3, 1, 3, 'จัดเรียงแผ่นรั้วในโกดัง', NULL, 'ยกของหนักใช้รถยกเท่านั้น', 3),
  (4, 2, 1, 'กวาดลานเหล็ก', 'เก็บเศษเหล็กและกวาดลาน', NULL, 1),
  (5, 2, 2, 'ล้างรางระบายน้ำ', NULL, NULL, 2),
  (6, 3, 1, 'งานแม่แบบ', NULL, NULL, 1);
INSERT INTO employees(id, emp_code, branch, first_th, last_th, nickname, department, position, role, is_demo, created_at, updated_at) VALUES
  (1, 'D001', 'ปราณบุรี', 'สมชาย', 'ใจดี', 'ชาย', 'การผลิต', 'พนักงานผลิต', 'employee', TRUE, 0, 0),
  (2, 'D002', 'ปราณบุรี', 'สมหญิง', 'รักงาน', 'หญิง', 'การผลิต', 'พนักงานผลิต', 'employee', TRUE, 0, 0),
  (3, 'D003', 'สระบุรี', 'อาทิตย์', 'แสงทอง', 'ทิตย์', 'คลังสินค้า', 'พนักงานคลัง', 'employee', TRUE, 0, 0),
  (4, 'D101', 'ปราณบุรี', 'เดชา', 'มั่นคง', 'เดช', 'การผลิต', 'หัวหน้ากะ', 'supervisor', TRUE, 0, 0),
  (5, 'D102', 'สระบุรี', 'วิไล', 'พึ่งพา', NULL, 'คลังสินค้า', 'หัวหน้าคลัง', 'supervisor', TRUE, 0, 0),
  (6, 'D201', 'สำนักงานใหญ่', 'ประเสริฐ', 'วงศ์ไทย', NULL, 'บริหาร', 'ผู้จัดการโรงงาน', 'executive', TRUE, 0, 0),
  (7, 'D901', 'สำนักงานใหญ่', 'ธนา', 'ระบบดี', 'นา', 'บุคคล', 'ผู้ดูแลระบบ', 'admin', TRUE, 0, 0);
INSERT INTO supervisor_factories(employee_id, factory_id) VALUES (4, 1), (5, 2);
INSERT INTO ot_entries(id, entry_no, employee_id, factory_id, project_id, job_id, area_id, work_date, planned_start, planned_end, started_at, ended_at, status, result, note_done, note_pending, reported_minutes, approved_minutes, needs_review, review_reason, submitted_at, decided_at, decided_by, locked, created_at, updated_at) VALUES
  (1, 'OT-2569-00001', 1, 1, 1, 1, 1, '2026-12-01', '17:00', '19:00', pg_temp.ms('2026-12-01','17:02'), pg_temp.ms('2026-12-01','19:01'), 'approved', 'done', 'ตัดหญ้าแนวรั้วหน้าเสร็จทั้งแนว', NULL, 119, 119, FALSE, NULL, pg_temp.ms('2026-12-01','19:01'), pg_temp.ms('2026-12-02','08:30'), 4, TRUE, 0, 0),
  (2, 'OT-2569-00002', 2, 1, 1, 2, 1, '2026-12-01', '17:00', '18:30', pg_temp.ms('2026-12-01','17:05'), pg_temp.ms('2026-12-01','18:35'), 'approved', 'partial', 'ทาสีรองพื้นได้ครึ่งแนว', 'เหลือสีจริงอีกหนึ่งรอบ', 90, 75, FALSE, NULL, pg_temp.ms('2026-12-01','18:35'), pg_temp.ms('2026-12-02','08:35'), 4, TRUE, 0, 0),
  (3, 'OT-2569-00003', 3, 2, 2, 4, 3, '2026-12-02', '17:00', '19:00', pg_temp.ms('2026-12-02','17:00'), pg_temp.ms('2026-12-02','19:10'), 'approved', 'done', 'กวาดลานและเก็บเศษเหล็กเรียบร้อย', NULL, 130, 130, FALSE, NULL, pg_temp.ms('2026-12-02','19:10'), pg_temp.ms('2026-12-03','09:00'), 5, TRUE, 0, 0),
  (4, 'OT-2569-00004', 1, 1, 1, 3, 2, '2026-12-03', '17:00', '19:00', pg_temp.ms('2026-12-03','17:01'), pg_temp.ms('2026-12-03','19:02'), 'approved', 'done', 'จัดเรียงแผ่นรั้ว 40 แผ่น', NULL, 121, 121, FALSE, NULL, pg_temp.ms('2026-12-03','19:02'), pg_temp.ms('2026-12-04','08:20'), 4, TRUE, 0, 0),
  (5, 'OT-2569-00005', 1, 1, 1, 1, 1, '2026-12-05', '17:00', '19:00', pg_temp.ms('2026-12-05','17:03'), pg_temp.ms('2026-12-05','19:00'), 'pending', 'done', 'ตัดหญ้าข้างโกดังเสร็จ', NULL, 117, NULL, FALSE, NULL, pg_temp.ms('2026-12-05','19:00'), NULL, NULL, FALSE, 0, 0),
  (6, 'OT-2569-00006', 2, 1, 1, 2, 1, '2026-12-05', '17:00', '18:30', pg_temp.ms('2026-12-05','17:00'), pg_temp.ms('2026-12-05','21:40'), 'pending', 'done', 'ทาสีจริงครบแนว', NULL, 280, NULL, TRUE, 'จบงานช้ากว่าแผนมากกว่า 2 ชั่วโมง', pg_temp.ms('2026-12-05','21:40'), NULL, NULL, FALSE, 0, 0),
  (7, 'OT-2569-00007', 3, 2, 2, 5, 3, '2026-12-05', '17:00', '19:00', pg_temp.ms('2026-12-05','17:10'), pg_temp.ms('2026-12-05','18:55'), 'returned', 'blocked', 'ล้างรางได้ครึ่งเดียว', 'ปั๊มน้ำเสีย', 105, NULL, FALSE, NULL, pg_temp.ms('2026-12-05','18:55'), pg_temp.ms('2026-12-06','09:10'), 5, FALSE, 0, 0),
  (8, 'OT-2569-00008', 2, 1, 1, 3, 2, '2026-12-07', '17:00', '19:00', pg_temp.ms('2026-12-07','17:00'), NULL, 'working', NULL, NULL, NULL, NULL, NULL, FALSE, NULL, NULL, NULL, NULL, FALSE, 0, 0);
INSERT INTO progress_notes(entry_id, note, created_at) VALUES (6, 'ทาสีรอบแรกเสร็จ รอแห้ง', pg_temp.ms('2026-12-05','18:20'));
INSERT INTO approvals(entry_id, actor_id, action, from_status, to_status, reason, old_minutes, new_minutes, created_at) VALUES
  (1, 4, 'approve', 'pending', 'approved', NULL, 119, 119, pg_temp.ms('2026-12-02','08:30')),
  (2, 4, 'adjust', 'pending', 'approved', 'หักเวลารอสีแห้ง 15 นาที', 90, 75, pg_temp.ms('2026-12-02','08:35')),
  (3, 5, 'approve', 'pending', 'approved', NULL, 130, 130, pg_temp.ms('2026-12-03','09:00')),
  (4, 4, 'approve', 'pending', 'approved', NULL, 121, 121, pg_temp.ms('2026-12-04','08:20')),
  (7, 5, 'return', 'pending', 'returned', 'ขอรูปหลังทำงานเพิ่ม', NULL, NULL, pg_temp.ms('2026-12-06','09:10'));
INSERT INTO line_accounts(line_user_id, claimed_emp_code, display_name, status, requested_at) VALUES ('Udemo0000000000000000000000000001', 'D003', 'Thit (สาธิต)', 'pending', pg_temp.ms('2026-12-06','10:15'));
INSERT INTO line_groups(chat_id, chat_type, name, factory_id, joined_at, last_event_at) VALUES ('Cdemo0000000000000000000000000001', 'group', 'OT ปราณบุรี (สาธิต)', 1, pg_temp.ms('2026-12-04','09:00'), pg_temp.ms('2026-12-06','17:05'));
INSERT INTO audit_log(actor_id, action, target, detail, created_at) VALUES (7, 'seed.demo', 'dev-seed.sql', 'ใส่ข้อมูลสาธิต', pg_temp.ms('2026-12-07','09:00'));
SELECT setval(pg_get_serial_sequence(t, 'id'), 1000) FROM unnest(ARRAY['factories', 'areas', 'projects', 'jobs', 'employees', 'ot_entries']) AS t;
