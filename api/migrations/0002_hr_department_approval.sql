ALTER TABLE employees DROP CONSTRAINT employees_role_check;
ALTER TABLE employees ADD CONSTRAINT employees_role_check
  CHECK (role IN ('employee','supervisor','executive','hr','admin'));

CREATE TABLE supervisor_departments (
  employee_id BIGINT NOT NULL REFERENCES employees(id) ON DELETE CASCADE,
  department TEXT NOT NULL,
  PRIMARY KEY (employee_id, department)
);
CREATE INDEX ix_supervisor_departments_department ON supervisor_departments(department);
INSERT INTO supervisor_departments(employee_id, department)
SELECT id, department FROM employees
WHERE role = 'supervisor' AND department IS NOT NULL AND btrim(department) <> ''
ON CONFLICT DO NOTHING;

ALTER TABLE ot_entries DROP CONSTRAINT ot_entries_status_check;
ALTER TABLE ot_entries ADD CONSTRAINT ot_entries_status_check
  CHECK (status IN ('working','pending','pending_hr','approved','returned','rejected'));
ALTER TABLE ot_entries ADD COLUMN supervisor_approved_by BIGINT REFERENCES employees(id);
ALTER TABLE ot_entries ADD COLUMN supervisor_approved_at BIGINT;
ALTER TABLE ot_entries ADD COLUMN hr_approved_by BIGINT REFERENCES employees(id);
ALTER TABLE ot_entries ADD COLUMN hr_approved_at BIGINT;
