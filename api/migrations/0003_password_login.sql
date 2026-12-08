ALTER TABLE employees ADD COLUMN login_username TEXT;
ALTER TABLE employees ADD COLUMN password_hash TEXT;
ALTER TABLE employees ADD COLUMN must_change_password BOOLEAN NOT NULL DEFAULT FALSE;
CREATE UNIQUE INDEX ux_employees_login_username ON employees (lower(login_username)) WHERE login_username IS NOT NULL;

-- บัญชีเริ่มต้นสำหรับกำหนดหัวหน้าแผนก เปลี่ยนรหัสทันทีเมื่อเข้าใช้ครั้งแรก
UPDATE employees
SET role = 'hr', login_username = 'hrkgf',
    password_hash = 'pbkdf2-sha256$180000$5b71412bc02bf354765e199f97ebbb25$ea094e5aad5e26d7de80c6f8495a1ef380689fa4d43358f275dd3ecbd3485a20',
    must_change_password = TRUE, updated_at = (extract(epoch FROM clock_timestamp()) * 1000)::bigint
WHERE id = (SELECT id FROM employees WHERE role = 'admin' AND active ORDER BY is_demo DESC, id LIMIT 1);
