"use client";
import { ReviewBadge, useReviewCounts, refreshReviewCounts } from "@/components/ReviewCounts";

import { EmployeeReview, type ClaimedEmployee } from "@/components/EmployeeReview";
import { LineProfile } from "@/components/LineProfile";
// หน้าผู้ดูแลระบบ: พนักงาน/บทบาท · นำเข้า Excel · รับรองบัญชี LINE · กลุ่ม LINE · โรงงาน/โครงการ/JOB · ประวัติระบบ
import { useEffect, useRef, useState } from "react";
import { api, errText, fmtDate, fmtDateStr, fmtTime, ROLE_TH, type Factory, type Job, type Me, type Project, type Role } from "@/lib/client";
import { ApprovalPanel } from "@/components/ApprovalPanel";
import { Loading, Tabs, toast, Top, useLoad, useStaff } from "@/components/ui";

type Tab = "emp" | "accounts" | "import" | "reviews" | "groups" | "proj" | "audit";
const TABS: [Tab, string][] = [["reviews", "งานรออนุมัติ"], ["emp", "พนักงาน"], ["accounts", "บัญชีผู้ใช้และสิทธิ์"], ["import", "นำเข้า Excel"], ["groups", "กลุ่ม LINE"], ["proj", "โรงงาน / โครงการ / JOB"], ["audit", "ประวัติระบบ"]];

/** เรียก API แล้วแจ้งผล — สำเร็จคืน true */
async function act(fn: () => Promise<unknown>, msg = "บันทึกแล้ว"): Promise<boolean> {
  try {
    await fn();
    toast(msg);
    return true;
  } catch (e) {
    toast(errText(e), "err");
    return false;
  }
}
const when = (ms: number | null) => (ms ? `${fmtDate(ms)} ${fmtTime(ms)}` : "-");

export default function AdminPage() {
  const me = useStaff("executive");
  const counts = useReviewCounts(me);
  const [tab, setTab] = useState<Tab>("emp");
  const settingsMenu = useRef<HTMLDetailsElement>(null);
  const settingsKeys: Tab[] = ['accounts', 'groups', 'audit'];
  const visibleTabs = me?.role === "executive" ? TABS.filter(([key]) => key !== "reviews") : TABS;
  return (
    <>
      <Top title={me?.role === "hr" ? "ผู้บริหารและ HR · ตั้งค่าระบบ" : "ผู้ดูแลระบบ OT"} me={me}>

        {me && <nav className="admin-navbar" aria-label="เมนูหลัก">
          {visibleTabs.filter(([key]) => !settingsKeys.includes(key)).map(([key,label]) => (
            <button key={key} type="button" aria-current={tab === key ? "page" : undefined} onClick={() => setTab(key)}>{label}{key === "reviews" && <ReviewBadge count={counts.total} />}</button>
          ))}
          <a className="dashboard-nav-link" href="/dashboard">Dashboard ผู้บริหาร</a>
          <a className="dashboard-nav-link" href="/dashboard/report">สรุป OT แบบละเอียด</a>
          <details ref={settingsMenu} onKeyDown={(event) => {
            if (event.key === "Escape" && settingsMenu.current) {
              settingsMenu.current.open = false;
              settingsMenu.current.querySelector("summary")?.focus();
            }
          }}>
            <summary className={settingsKeys.includes(tab) ? "selected" : ""}>ตั้งค่า</summary>
            <div>{visibleTabs.filter(([key]) => settingsKeys.includes(key)).map(([key,label]) => (
              <button key={key} type="button" aria-current={tab === key ? "page" : undefined} onClick={() => {
                setTab(key);
                if (settingsMenu.current) {
                  settingsMenu.current.open = false;
                  settingsMenu.current.querySelector("summary")?.focus();
                }
              }}>{label}</button>
            ))}</div>
          </details>
        </nav>}
      </Top>
      <main className="wide admin-workspace">
        {me && (
          <>

            <div className="card">
              {(tab === "emp" || tab === "accounts") && <Employees me={me} view={tab} />}
              {tab === "import" && <ImportExcel />}
              {tab === "reviews" && <ApprovalPanel me={me} counts={counts} linePanel={<LineAccounts />} />}
              {tab === "groups" && <LineGroups />}
              {tab === "proj" && <Projects />}
              {tab === "audit" && <AuditLog />}
            </div>
          </>
        )}
      </main>
    </>
  );
}

// ---------- พนักงาน ----------
type Emp = { id: number; emp_code: string; first_th: string | null; last_th: string | null; nickname: string | null; branch: string | null; department: string | null; position: string | null; role: Role; active: boolean; is_demo: boolean; factory_ids: number[]; managed_departments: string[]; login_username: string | null; must_change_password: boolean; line_status: string | null };
const LINE_STATUS: Record<string, string> = { verified: "✅ ผูกแล้ว", pending: "⏳ รอรับรอง", rejected: "⛔ ปฏิเสธ" };

function Employees({ me, view }: { me: Me; view: "emp" | "accounts" }) {
  const { data: rows, error, reload } = useLoad(() => api<Emp[]>("GET", "/api/admin/employees"));
  const [q, setQ] = useState("");
  const [selectedDepartment, setSelectedDepartment] = useState('');
  const [category, setCategory] = useState<"leaders" | "staff" | "privileged">("leaders");
  if (!rows) return <Loading error={error} />;
  const departments = [...new Set(rows.map((r) => r.department?.trim()).filter((d): d is string => !!d))].sort((a, b) => a.localeCompare(b, "th"));
  const update = async (id: number, body: object) => {
    const ok = await act(() => api("PUT", `/api/admin/employees/${id}`, body));
    if (ok) reload();
    return ok;
  };
  const needle = q.trim().toLowerCase();
  const shown = needle ? rows.filter((r) => [r.emp_code, r.first_th, r.last_th, r.nickname, r.department].some((v) => v?.toLowerCase().includes(needle))) : rows;
  const sortRows = (list: Emp[]) => [...list].sort((a, b) => (a.department ?? "").localeCompare(b.department ?? "", "th") || a.emp_code.localeCompare(b.emp_code));
  const leaders = sortRows(shown.filter((r) => r.role === "supervisor"));
  const staff = sortRows(shown.filter((r) => r.role === "employee"));
  const privileged = sortRows(shown.filter((r) => !["supervisor", "employee"].includes(r.role)));
  const selectedRows = { leaders, staff, privileged }[category];
  const accountTabs: [typeof category, string][] = [
    ["leaders", `หัวหน้าแผนก (${leaders.length})`],
    ["staff", `พนักงาน (${staff.length})`],
    ["privileged", `ผู้บริหาร / HR / ผู้ดูแลระบบ (${privileged.length})`],
  ];
  if (view === "accounts") return (
    <>
      <h2 className="gap">บัญชีผู้ใช้และสิทธิ์</h2>
      <label className="f" htmlFor="emp-q">ค้นหา (รหัส / ชื่อ / แผนก)</label>
      <input id="emp-q" type="search" value={q} onChange={(e) => setQ(e.target.value)} style={{ maxWidth: 360, marginBottom: 10 }} />
      <Tabs value={category} onChange={setCategory} options={accountTabs} />
      <div className="tbl">
        <table>
          <thead>
            <tr><th>รหัส</th><th>ชื่อ</th><th>แผนก / ตำแหน่ง</th><th>บทบาท</th><th>บัญชีเข้าใช้</th><th>LINE</th><th>ใช้งาน</th></tr>
          </thead>
          <tbody>
            {selectedRows.map((r) => <EmployeeTableRow key={r.id} r={r} me={me} update={update} />)}
            {!selectedRows.length && <tr><td colSpan={7} className="muted">{needle ? "ไม่พบรายชื่อที่ค้นหาในหมวดนี้" : "ยังไม่มีรายชื่อในหมวดนี้"}</td></tr>}
          </tbody>
        </table>
      </div>
    </>
  );
  if (!departments.length) return <p>ยังไม่มีแผนก</p>;
  const dep = departments.includes(selectedDepartment) ? selectedDepartment : departments[0];
  const members = rows.filter((r) => r.active && r.department?.trim() === dep);
  const heads = rows.filter((r) => r.active && r.role === "supervisor" && r.managed_departments.includes(dep));
  const positions = [...new Set(members.map((r) => r.position?.trim() || "ไม่ระบุตำแหน่ง"))].sort((a, b) => a.localeCompare(b, "th"));
  return (
    <div className="dept-browser">
      <nav className="dept-nav" aria-label="เลือกแผนก">
        <h2><span className="dept-brand">KG</span> แผนก</h2>
        {departments.map((name) => (
          <button type="button" key={name} aria-pressed={name === dep} onClick={() => setSelectedDepartment(name)}>
            <strong>{name}</strong><small>{rows.filter((r) => r.active && r.department?.trim() === name).length} คน</small>
          </button>
        ))}
      </nav>
      <section key={dep} aria-label={dep}>
        <h2>แผนก{dep}</h2>
        <dl className="dept-summary">
          <div><dt>พนักงาน</dt><dd>{members.length} <small>คน</small></dd></div>
          <div><dt>ตำแหน่งงาน</dt><dd>{positions.length} <small>ตำแหน่ง</small></dd></div>
          <div><dt>หัวหน้าแผนก</dt><dd className="dept-lead">{heads.length ? heads.map((h) => <span key={h.id}>{h.first_th} {h.last_th} <small>{h.emp_code}</small></span>) : "ยังไม่ได้กำหนด"}</dd></div>
        </dl>
        <div className="dept-roster">
          <h3>รายชื่อตามตำแหน่ง</h3>
          <p className="muted">เปิดตำแหน่งแล้วเลือกชื่อเพื่อกำหนดหัวหน้าแผนก</p>
                {positions.map((position) => {
                  const positionMembers = members.filter((r) => (r.position?.trim() || "ไม่ระบุตำแหน่ง") === position);
                  return (
                    <details key={position} className="position-group">
                      <summary><b>{position}</b><span>{positionMembers.length} คน</span></summary>
                      <div className="position-members">
                        {positionMembers.map((r) => {
                          const checked = r.role === "supervisor" && r.managed_departments.includes(dep);
                          const restricted = ["admin", "executive", "hr"].includes(r.role);
                          return <label key={r.id} className="department-member"><input type="checkbox" checked={checked} disabled={restricted || r.id === me.id} onChange={(e) => {
                            const next = e.target.checked ? [...new Set([...r.managed_departments, dep])] : r.managed_departments.filter((x) => x !== dep);
                            update(r.id, { role: e.target.checked ? "supervisor" : next.length ? "supervisor" : "employee", departmentNames: next });
                          }} /><span><b>{r.first_th} {r.last_th}</b><small>{r.emp_code}{r.nickname ? ` · ${r.nickname}` : ""}</small></span></label>;
                        })}
                      </div>
                    </details>
                  );
                })}
                {!members.length && <span className="muted">ไม่มีพนักงานในแผนกนี้</span>}
        </div>
      </section>
    </div>
  );
}

function EmployeeTableRow({ r, me, update }: { r: Emp; me: Me; update: (id: number, body: object) => Promise<boolean> }) {
  return (
    <tr className={r.active ? "" : "dim"}>
      <td className="nw">{r.emp_code}{r.is_demo && <span className="muted"> (สาธิต)</span>}</td>
      <td>{r.first_th} {r.last_th} {r.nickname ? `(${r.nickname})` : ""}</td>
      <td className="muted">{r.department} / {r.position}</td>
      <td>
        <select aria-label={`บทบาทของ ${r.emp_code}`} value={r.role} disabled={r.id === me.id || (me.role !== "admin" && ["admin", "executive"].includes(r.role))} onChange={(e) => update(r.id, { role: e.target.value })}>
          {(me.role === "admin" ? Object.keys(ROLE_TH) as Role[] : ["employee", "supervisor", "hr"] as Role[]).map((k) => <option key={k} value={k}>{ROLE_TH[k]}</option>)}
        </select>
      </td>
      <td><EmployeeAccess r={r} disabled={r.id === me.id || (me.role !== "admin" && ["admin", "executive"].includes(r.role))} update={update} /></td>
      <td className="nw">{r.line_status ? (LINE_STATUS[r.line_status] ?? r.line_status) : "-"}</td>
      <td><input type="checkbox" aria-label={`เปิดใช้งาน ${r.emp_code}`} checked={r.active} disabled={r.id === me.id} onChange={(e) => update(r.id, { active: e.target.checked })} /></td>
    </tr>
  );
}

function EmployeeAccess({ r, disabled, update }: { r: Emp; disabled: boolean; update: (id: number, body: object) => Promise<boolean> }) {
  const [username, setUsername] = useState(r.login_username ?? "");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  useEffect(() => setUsername(r.login_username ?? ""), [r.login_username]);
  async function save() {
    if (!username.trim()) return toast("กรอกชื่อผู้ใช้ก่อน", "err");
    if (password && password.length < 10) return toast("รหัสผ่านเริ่มต้นต้องยาวอย่างน้อย 10 ตัวอักษร", "err");
    if (username.trim().toLowerCase() === (r.login_username ?? "") && !password) return toast("ไม่มีข้อมูลที่เปลี่ยนแปลง", "err");
    setBusy(true);
    try {
      const ok = await update(r.id, { loginUsername: username.trim(), newPassword: password || undefined });
      if (ok && password) setPassword("");
    } finally { setBusy(false); }
  }
  return (
    <div className="employee-access">
      <input aria-label={`ชื่อผู้ใช้ ${r.emp_code}`} value={username} onChange={(e) => setUsername(e.target.value)} placeholder="ชื่อผู้ใช้" disabled={disabled} autoCapitalize="none" spellCheck={false} />
      <input aria-label={`ตั้งรหัสผ่าน ${r.emp_code}`} type="password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder={r.login_username ? "รหัสใหม่ (ถ้าต้องการรีเซ็ต)" : "รหัสเริ่มต้นใหม่ · 10 ตัวขึ้นไป"} disabled={disabled} autoComplete="new-password" />
      <button type="button" className="btn sm secondary" disabled={disabled || busy} onClick={save}>{busy ? "กำลังบันทึก" : "บันทึกบัญชี"}</button>
      {r.must_change_password && <small className="muted">รอเปลี่ยนรหัสเมื่อเข้าใช้ครั้งแรก</small>}
    </div>
  );
}

// ---------- นำเข้า Excel ----------
type ImportRow = { row: number; emp_code: string | null; first_th: string | null; last_th: string | null; branch: string | null; department: string | null; start_date: string | null; problems: string[]; action: string; diff: string[] };
type Preview = { errors: string[]; rows: ImportRow[]; summary: { total: number; new: number; changed: number; same: number; invalid: number } };

function ImportExcel() {
  const input = useRef<HTMLInputElement>(null);
  const [file, setFile] = useState<{ name: string; buf: ArrayBuffer } | null>(null);
  const [p, setP] = useState<Preview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);

  async function preview() {
    const f = input.current?.files?.[0];
    if (!f) return toast("เลือกไฟล์ก่อน", "err");
    setBusy(true);
    setError(null);
    setDone(null);
    try {
      const buf = await f.arrayBuffer();
      setP(await api<Preview>("POST", "/api/admin/import/preview", buf));
      setFile({ name: f.name, buf });
    } catch (e) {
      setP(null);
      setError(errText(e));
    }
    setBusy(false);
  }
  async function commit() {
    if (!file) return;
    setBusy(true);
    try {
      const r = await api<{ inserted: number; updated: number; skipped: number }>("POST", `/api/admin/import/commit?filename=${encodeURIComponent(file.name)}`, file.buf);
      setDone(`นำเข้าแล้ว: ใหม่ ${r.inserted} · อัปเดต ${r.updated} · ข้าม ${r.skipped}`);
      setP(null);
    } catch (e) {
      toast(errText(e), "err");
    }
    setBusy(false);
  }
  const s = p?.summary;
  return (
    <>
      <h2>นำเข้ารายชื่อพนักงานจาก Excel</h2>
      <div className="muted">
        รองรับไฟล์ .xlsx (คอลัมน์: สาขา, รหัสพนักงาน, ชื่อ/นามสกุลไทย, ชื่อ/นามสกุลอีกภาษา, สัญชาติ, ชื่อเล่น, แผนก, ตำแหน่ง, วันเริ่มงาน, วันสิ้นสุดทดลองงาน) · ใช้รหัสพนักงานเป็นกุญแจ (เก็บเป็นข้อความ รักษาเลขศูนย์นำหน้า) · ระบบแสดงตัวอย่างและข้อผิดพลาดก่อน แล้วจึงยืนยัน
      </div>
      <label className="f" htmlFor="xf">ไฟล์รายชื่อ (.xlsx)</label>
      <input id="xf" ref={input} type="file" accept=".xlsx" onChange={() => { setP(null); setDone(null); }} />
      <button type="button" className="btn" style={{ marginTop: 12 }} disabled={busy} onClick={preview}>1) ตรวจตัวอย่าง</button>
      {error && <div className="alert err">{error}</div>}
      {done && <div className="alert ok">{done}</div>}
      {p && s && (
        <>
          {p.errors.length > 0 && <div className="alert err">{p.errors.map((x) => <div key={x}>{x}</div>)}</div>}
          <div className="kpi" style={{ marginTop: 10 }}>
            {[[s.total, "แถวทั้งหมด"], [s.new, "เพิ่มใหม่"], [s.changed, "อัปเดต"], [s.same, "เหมือนเดิม"], [s.invalid, "ข้าม (มีปัญหา)"]].map(([v, l]) => (
              <div key={l} className="k">
                <div className={`v${l === "ข้าม (มีปัญหา)" && v ? " bad-text" : ""}`}>{v}</div>
                <div className="l">{l}</div>
              </div>
            ))}
          </div>
          <div className="tbl" style={{ marginTop: 10 }}>
            <table>
              <thead>
                <tr><th>แถว</th><th>รหัส</th><th>ชื่อ</th><th>สาขา</th><th>แผนก</th><th>เริ่มงาน</th><th>ผล</th></tr>
              </thead>
              <tbody>
                {p.rows.map((r) => (
                  <tr key={r.row} className={r.problems.length ? "bad-row" : ""}>
                    <td>{r.row}</td>
                    <td>{r.emp_code}</td>
                    <td>{r.first_th} {r.last_th}</td>
                    <td>{r.branch}</td>
                    <td>{r.department}</td>
                    <td className="nw">{r.start_date ? fmtDateStr(r.start_date) : "-"}</td>
                    <td>{r.problems.length ? <span className="bad-text">{r.problems.join("; ")}</span> : `${r.action}${r.diff.length ? ` (${r.diff.join(", ")})` : ""}`}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {p.errors.length === 0 && (
            <button type="button" className="btn ok" style={{ marginTop: 12 }} disabled={busy || s.new + s.changed === 0} onClick={commit}>
              2) ยืนยันนำเข้า ({s.new} ใหม่ · {s.changed} อัปเดต · ข้าม {s.invalid})
            </button>
          )}
        </>
      )}
    </>
  );
}

// ---------- บัญชี LINE ----------
type LineAccount = ClaimedEmployee & { picture_url: string | null; id: number; line_user_id: string; display_name: string | null; claimed_emp_code: string | null; claimed_first_th: string | null; claimed_nickname: string | null; claimed_department: string | null; emp_code: string | null; first_th: string | null; status: string; requested_at: number };

function LineAccounts() {
  const { data: rows, error, reload } = useLoad(() => api<LineAccount[]>("GET", "/api/admin/line-accounts"));
  if (!rows) return <Loading error={error} />;
  const pending = rows.filter(row => row.status === "pending");
  return (
    <>
      <h2>คำขอผูกบัญชี LINE</h2>
      <div className="muted">พนักงานกรอกรหัสจาก LINE → ผู้ดูแลตรวจสอบตัวตน (เช่น ถามหัวหน้า/ดูบัตร) แล้วรับรอง · บัญชี LINE หนึ่งผูกได้หนึ่งคน และพนักงานหนึ่งคนผูกได้บัญชีเดียว</div>
      <div className="stack">
        {pending.length === 0 && <p className="muted">ไม่มีคำขอรอรับรอง</p>}
        {pending.map(r => <LineRow key={`${r.id}:${r.status}`} r={r} reload={reload} />)}
      </div>
    </>
  );
}
function LineRow({ r, reload }: { r: LineAccount; reload: () => void }) {
  const verify = async (action: "verify" | "reject") => {
    const saved = await act(() => api("POST", `/api/admin/line-accounts/${r.id}/verify`, { action }), action === "verify" ? "รับรองแล้ว" : "ปฏิเสธแล้ว");
    if (saved) refreshReviewCounts();
    reload();
  };
  return (
    <article className="card line-request">
      <header className="line-request-head">
        <LineProfile name={r.display_name} picture={r.picture_url} />
        <div><strong>{LINE_STATUS[r.status] ?? r.status}</strong><div className="muted">ส่งคำขอ {fmtDate(r.requested_at)}</div></div>
      </header>
      <EmployeeReview employee={r} />
      {r.emp_code && <p>ผูกกับ {r.emp_code} {r.first_th}</p>}
      <details><summary>ดู LINE User ID</summary><small>{r.line_user_id}</small></details>
      {r.status === "pending" && <footer className="row">
        <button type="button" className="btn ok" disabled={!r.claimed_emp_code} onClick={() => verify("verify")}>รับรอง</button>
        <button type="button" className="btn bad" onClick={() => verify("reject")}>ปฏิเสธ</button>
      </footer>}
    </article>
  );
}

// ---------- กลุ่ม LINE ----------
type LineGroup = { id: number; chat_id: string; chat_type: string; name: string | null; factory_id: number | null; active: boolean; joined_at: number; last_event_at: number | null };

function LineGroups() {
  const { data, error, reload } = useLoad(() => Promise.all([api<LineGroup[]>("GET", "/api/admin/line-groups"), api<Factory[]>("GET", "/api/factories")]));
  if (!data) return <Loading error={error} />;
  const [rows, factories] = data;
  return (
    <>
      <h2>กลุ่ม LINE ที่บอทอยู่ ({rows.filter((r) => r.active).length})</h2>
      <div className="muted">
        เชิญบอทเข้ากลุ่ม LINE ได้เลย (ต้องเปิด &quot;อนุญาตให้บัญชีเข้าร่วมแชทกลุ่ม&quot; ใน LINE OA Manager) · ในกลุ่มบอทตอบเฉพาะเมื่อพิมพ์ &quot;เมนู&quot; / &quot;OT&quot; หรือแท็กบอท · ไม่แสดงชั่วโมงของใครในกลุ่ม · รูปที่ส่งในกลุ่มไม่บันทึกเป็นหลักฐาน OT · ผูกกลุ่มกับโรงงานไว้ใช้แจ้งเตือนในอนาคต (ยังไม่ส่งแจ้งเตือนอัตโนมัติ)
      </div>
      <div className="tbl">
        <table>
          <thead>
            <tr><th>ชื่อกลุ่ม</th><th>ประเภท</th><th>โรงงาน</th><th>สถานะ</th><th>เข้ากลุ่มเมื่อ</th><th>ใช้ล่าสุด</th><th /></tr>
          </thead>
          <tbody>
            {rows.length === 0 && <tr><td colSpan={7} className="muted">ยังไม่มีกลุ่ม — เชิญบอทเข้ากลุ่ม LINE แล้วกลุ่มจะแสดงที่นี่</td></tr>}
            {rows.map((r) => (
              <GroupRow key={r.id} r={r} factories={factories} reload={reload} />
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}
function GroupRow({ r, factories, reload }: { r: LineGroup; factories: Factory[]; reload: () => void }) {
  const [name, setName] = useState(r.name ?? "");
  const [factory, setFactory] = useState(String(r.factory_id ?? ""));
  return (
    <tr className={r.active ? "" : "dim"}>
      <td>
        <input aria-label="ชื่อกลุ่ม" value={name} placeholder="(ไม่ทราบชื่อ)" onChange={(e) => setName(e.target.value)} style={{ width: 180 }} />
        <div className="muted" style={{ fontSize: 12 }}>{r.chat_id}</div>
      </td>
      <td className="nw">{r.chat_type === "room" ? "ห้องแชทหลายคน" : "กลุ่ม"}</td>
      <td>
        <select aria-label="โรงงานของกลุ่ม" value={factory} onChange={(e) => setFactory(e.target.value)}>
          <option value="">— ไม่ระบุ —</option>
          {factories.map((f) => (
            <option key={f.id} value={f.id}>{f.name}</option>
          ))}
        </select>
      </td>
      <td className="nw">{r.active ? "✅ อยู่ในกลุ่ม" : "ออกจากกลุ่มแล้ว"}</td>
      <td className="muted nw">{when(r.joined_at)}</td>
      <td className="muted nw">{when(r.last_event_at)}</td>
      <td>
        <button type="button" className="btn sm secondary" onClick={async () => { await act(() => api("PUT", `/api/admin/line-groups/${r.id}`, { name, factoryId: factory || null })); reload(); }}>
          บันทึก
        </button>
      </td>
    </tr>
  );
}

// ---------- โรงงาน / โครงการ / JOB ----------
function Projects() {
  const { data, error, reload } = useLoad(() => Promise.all([api<Factory[]>("GET", "/api/factories"), api<Project[]>("GET", "/api/projects")]));
  const [nf, setNf] = useState({ code: "", name: "" });
  const [np, setNp] = useState({ factoryId: "", name: "", dateStart: "", dateEnd: "" });
  if (!data) return <Loading error={error} />;
  const [factories, projects] = data;
  const run = async (fn: () => Promise<unknown>, after?: () => void) => {
    if (await act(fn)) after?.();
    reload();
  };
  const addArea = (f: Factory) => {
    const name = window.prompt(`ชื่อพื้นที่ทำงานใหม่ของ ${f.name}`);
    if (name?.trim()) run(() => api("POST", `/api/admin/factories/${f.id}/areas`, { name: name.trim() }));
  };
  return (
    <>
      <h2>โรงงาน</h2>
      {factories.map((f) => (
        <div key={f.id} style={{ marginBottom: 6 }}>
          <b>{f.name}</b> ({f.code}) · พื้นที่: {f.areas.map((a) => a.name).join(", ") || "-"}{" "}
          <button type="button" className="btn sm secondary" onClick={() => addArea(f)}>+ พื้นที่</button>
        </div>
      ))}
      <div className="row" style={{ marginTop: 8 }}>
        <input aria-label="รหัสโรงงานใหม่" placeholder="รหัสโรงงาน เช่น PRANON" value={nf.code} onChange={(e) => setNf({ ...nf, code: e.target.value })} />
        <input aria-label="ชื่อโรงงานใหม่" placeholder="ชื่อโรงงาน" value={nf.name} onChange={(e) => setNf({ ...nf, name: e.target.value })} />
        <button type="button" className="btn sm" onClick={() => run(() => api("POST", "/api/admin/factories", { code: nf.code.trim(), name: nf.name.trim() }), () => setNf({ code: "", name: "" }))}>+ เพิ่มโรงงาน</button>
      </div>

      <h2 className="gap" style={{ marginTop: 20 }}>โครงการและ JOB</h2>
      <div className="muted">
        JOB เก็บแยกตามโรงงานและโครงการ (เลข JOB เดียวกันคนละโครงการ = งานคนละอย่าง) · แม่แบบที่ยังไม่กำหนดโรงงานใช้เริ่มงานไม่ได้จนกว่าจะเลือกโรงงาน · ค่าเวลาทุกอย่างแก้ได้
      </div>
      {projects.map((p) => (
        <ProjectCard key={p.id} p={p} factories={factories} run={run} />
      ))}
      <h3 style={{ marginTop: 16 }}>เพิ่มโครงการ</h3>
      <div className="row">
        <select aria-label="โรงงานของโครงการใหม่" value={np.factoryId} onChange={(e) => setNp({ ...np, factoryId: e.target.value })}>
          <option value="">(แม่แบบ ไม่ระบุโรงงาน)</option>
          {factories.map((f) => (
            <option key={f.id} value={f.id}>{f.name}</option>
          ))}
        </select>
        <input aria-label="ชื่อโครงการใหม่" placeholder="ชื่อโครงการใหม่" value={np.name} onChange={(e) => setNp({ ...np, name: e.target.value })} />
        <input aria-label="วันเริ่มโครงการ" type="date" value={np.dateStart} onChange={(e) => setNp({ ...np, dateStart: e.target.value })} />
        <input aria-label="วันสิ้นสุดโครงการ" type="date" value={np.dateEnd} onChange={(e) => setNp({ ...np, dateEnd: e.target.value })} />
        <button type="button" className="btn sm" onClick={() => run(() => api("POST", "/api/admin/projects", { ...np, factoryId: np.factoryId || null }), () => setNp({ factoryId: "", name: "", dateStart: "", dateEnd: "" }))}>+ เพิ่มโครงการ</button>
      </div>
    </>
  );
}

type Run = (fn: () => Promise<unknown>, after?: () => void) => Promise<void>;
function ProjectCard({ p, factories, run }: { p: Project; factories: Factory[]; run: Run }) {
  const [f, setF] = useState({ factoryId: String(p.factory_id ?? ""), plannedStart: p.planned_start, plannedEndOptions: p.planned_end_options, otWindowStart: p.ot_window_start ?? "" });
  const [nj, setNj] = useState({ name: "", detail: "" });
  return (
    <div className="card" style={{ marginTop: 10 }}>
      <b>{p.name}</b>{" "}
      {p.is_template ? <span className="badge s-pending">แม่แบบ — รอกำหนดโรงงาน</span> : <span className="badge s-approved">{p.factory_name}</span>} {!p.active && <span className="badge s-rejected">ปิดใช้งาน</span>}
      <div className="muted">
        {(p.date_start || p.date_end) && `${p.date_start ? fmtDateStr(p.date_start) : "…"} – ${p.date_end ? fmtDateStr(p.date_end) : "…"} · `}เริ่มตามแผน {p.planned_start} · เลิก {p.planned_end_options} · หน้าต่าง OT {p.ot_window_start ?? "-"}–{p.ot_window_end ?? "ไม่จำกัด"} · หักพัก: {p.break_mode === "reported" ? "ตามที่รายงาน" : "ไม่หัก"} · ปัดเศษ: {p.rounding === "none" ? "ไม่ปัด" : `${p.rounding} นาที`}
      </div>
      <div className="row end" style={{ marginTop: 6 }}>
        <label className="fl">
          โรงงาน
          <select value={f.factoryId} onChange={(e) => setF({ ...f, factoryId: e.target.value })}>
            <option value="">— กำหนดโรงงาน —</option>
            {factories.map((x) => (
              <option key={x.id} value={x.id}>{x.name}</option>
            ))}
          </select>
        </label>
        <label className="fl">
          เริ่มตามแผน
          <input placeholder="17:00" value={f.plannedStart} onChange={(e) => setF({ ...f, plannedStart: e.target.value })} />
        </label>
        <label className="fl">
          ตัวเลือกเวลาเลิก
          <input placeholder="18:30,19:00" value={f.plannedEndOptions} onChange={(e) => setF({ ...f, plannedEndOptions: e.target.value })} />
        </label>
        <label className="fl">
          นับ OT ตั้งแต่
          <input placeholder="17:00" value={f.otWindowStart} onChange={(e) => setF({ ...f, otWindowStart: e.target.value })} />
        </label>
        <div className="btns">
          <button type="button" className="btn sm" onClick={() => run(() => api("PUT", `/api/admin/projects/${p.id}`, { ...f, factoryId: f.factoryId || null }))}>บันทึก</button>
          <button type="button" className="btn sm secondary" onClick={() => run(() => api("PUT", `/api/admin/projects/${p.id}`, { active: !p.active }))}>{p.active ? "ปิดใช้งาน" : "เปิดใช้งาน"}</button>
        </div>
      </div>
      <div className="tbl" style={{ marginTop: 8, maxHeight: "none" }}>
        <table>
          <thead>
            <tr><th>JOB</th><th>งาน</th><th>รายละเอียด</th><th>ข้อควรระวัง</th><th className="n">ลำดับ</th><th>ใช้งาน</th></tr>
          </thead>
          <tbody>
            {p.jobs.map((j) => (
              <JobRow key={j.id} j={j} run={run} />
            ))}
          </tbody>
        </table>
      </div>
      <div className="row" style={{ marginTop: 6 }}>
        <input aria-label="ชื่อ JOB ใหม่" placeholder="ชื่อ JOB ใหม่" value={nj.name} onChange={(e) => setNj({ ...nj, name: e.target.value })} />
        <input aria-label="รายละเอียด JOB ใหม่" placeholder="รายละเอียด" value={nj.detail} onChange={(e) => setNj({ ...nj, detail: e.target.value })} />
        <button type="button" className="btn sm secondary" onClick={() => run(() => api("POST", `/api/admin/projects/${p.id}/jobs`, nj), () => setNj({ name: "", detail: "" }))}>+ เพิ่ม JOB</button>
      </div>
    </div>
  );
}
function JobRow({ j, run }: { j: Job; run: Run }) {
  const [f, setF] = useState({ name: j.name, detail: j.detail ?? "", caution: j.caution ?? "", sortOrder: String(j.sort_order), active: j.active });
  return (
    <tr className={j.active ? "" : "dim"}>
      <td>{j.seq_no}</td>
      <td><input aria-label={`ชื่อ JOB ${j.seq_no}`} value={f.name} onChange={(e) => setF({ ...f, name: e.target.value })} /></td>
      <td><input aria-label={`รายละเอียด JOB ${j.seq_no}`} value={f.detail} onChange={(e) => setF({ ...f, detail: e.target.value })} /></td>
      <td><input aria-label={`ข้อควรระวัง JOB ${j.seq_no}`} value={f.caution} onChange={(e) => setF({ ...f, caution: e.target.value })} /></td>
      <td className="n"><input aria-label={`ลำดับ JOB ${j.seq_no}`} type="number" value={f.sortOrder} onChange={(e) => setF({ ...f, sortOrder: e.target.value })} style={{ width: 70, minWidth: 70 }} /></td>
      <td className="nw">
        <input type="checkbox" aria-label={`เปิดใช้ JOB ${j.seq_no}`} checked={f.active} onChange={(e) => setF({ ...f, active: e.target.checked })} />{" "}
        <button type="button" className="btn sm secondary" onClick={() => run(() => api("PUT", `/api/admin/jobs/${j.id}`, { ...f, sortOrder: Number(f.sortOrder) }))}>บันทึก</button>
      </td>
    </tr>
  );
}

// ---------- ประวัติระบบ ----------
type Audit = { id: number; created_at: number; emp_code: string | null; action: string; target: string | null; detail: string | null };
function AuditLog() {
  const { data: rows, error } = useLoad(() => api<Audit[]>("GET", "/api/admin/audit"));
  if (!rows) return <Loading error={error} />;
  return (
    <>
      <h2>ประวัติระบบ (200 รายการล่าสุด)</h2>
      <div className="tbl">
        <table>
          <thead>
            <tr><th>เมื่อ</th><th>ผู้ทำ</th><th>การกระทำ</th><th>เป้าหมาย</th><th>รายละเอียด</th></tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.id}>
                <td className="muted nw">{when(r.created_at)}</td>
                <td>{r.emp_code ?? "-"}</td>
                <td>{r.action}</td>
                <td>{r.target}</td>
                <td className="muted" style={{ wordBreak: "break-word" }}>{r.detail}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}
