"use client";
// Dashboard ผู้บริหาร: ตัวกรอง → ยอดรวมทุกมุมมองจากข้อมูลชุดเดียวกัน + ส่งออก CSV
import { useState } from "react";
import { api, bkkDay, fmtDateStr, hours, type Entry, type Status } from "@/lib/client";
import { Badge, JobNo, Loading, Tabs, Top, useLoad, useStaff } from "@/components/ui";
import { EntryDetail } from "@/components/EntryDetail";

type Total = { key: string | number; approvedMinutes: number; pendingMinutes: number; approvedHours: string; pendingHours: string; employees: number; days: number; count: number };
type ByFactory = Total & { name: string | null };
type ByJob = Total & { factory_id: number; factory_name: string; job_id: number; job_seq: number; job_name: string };
type ByEmployee = Total & { key: number; emp_code: string; name: string; nickname: string | null; department: string | null; branch: string | null; is_demo: boolean; factories: string[]; jobs: string[] };
type MatrixRow = { emp_code: string; name: string; cells: Record<string, { approved: number; pending: number }>; approved: number; pending: number };
type Dash = {
  summary: { approvedMinutes: number; pendingMinutes: number; approvedHours: string; pendingHours: string; employees: number; pendingCount: number; issueCount: number; entries: number };
  byFactory: ByFactory[];
  byJob: ByJob[];
  byEmployee: ByEmployee[];
  byDate: Total[];
  byWeek: Total[];
  byMonth: Total[];
  matrixEmployeeDate: { dates: string[]; rows: MatrixRow[] };
  issues: Entry[];
  entries: Entry[];
};
type Options = {
  factories: { id: number; name: string }[];
  branches: string[];
  departments: string[];
  employees: { id: number; emp_code: string; first_th: string | null; is_demo: boolean }[];
  projects: { id: number; name: string }[];
  jobs: { id: number; seq_no: number; name: string }[];
  statuses: Record<Status, string>;
};
type Filter = Record<"dateFrom" | "dateTo" | "factoryId" | "branch" | "department" | "employeeId" | "projectId" | "jobId" | "status", string>;
const EMPTY: Filter = { dateFrom: "", dateTo: "", factoryId: "", branch: "", department: "", employeeId: "", projectId: "", jobId: "", status: "" };
const query = (f: Filter) => new URLSearchParams(Object.entries(f).filter(([, v]) => v)).toString();

type Tab = "factory" | "employee" | "matrix" | "fj" | "trend" | "issues" | "entries";
const TABS: [Tab, string][] = [["factory", "รายโรงงาน"], ["employee", "รายคน"], ["matrix", "พนักงาน × วันที่"], ["fj", "โรงงาน × JOB"], ["trend", "แนวโน้ม"], ["issues", "ต้องติดตาม"], ["entries", "รายการทั้งหมด"]];

export default function DashboardPage() {
  const me = useStaff("executive");
  const { data: opt, error } = useLoad(async () => {
    const o = await api<Options>("GET", "/api/dashboard/options");
    // ค่าเริ่มต้น: ต้นเดือนนี้ถึงวันนี้ (เวลาไทย)
    const today = bkkDay(Date.now());
    return { o, initial: { ...EMPTY, dateFrom: `${today.slice(0, 8)}01`, dateTo: today } };
  });
  return (
    <>
      <Top title="Dashboard OT — ผู้บริหาร" me={me}>{me && <a className="toplink" href="/dashboard/report">สรุป OT แบบละเอียด</a>}</Top>
      <main className="wide">{me && (opt ? <Board opt={opt.o} initial={opt.initial} /> : <div className="card"><Loading error={error} /></div>)}</main>
    </>
  );
}

function Board({ opt, initial }: { opt: Options; initial: Filter }) {
  const [form, setForm] = useState<Filter>(initial);
  const [applied, setApplied] = useState<Filter>(initial);
  const [tab, setTab] = useState<Tab>("factory");
  const { data: d, error, loading } = useLoad(() => api<Dash>("GET", `/api/dashboard?${query(applied)}`), query(applied));
  const set = (k: keyof Filter) => (e: { target: { value: string } }) => setForm({ ...form, [k]: e.target.value });
  const select = (k: keyof Filter, label: string, items: [string | number, string][]) => (
    <div>
      <label className="f" htmlFor={`f-${k}`}>{label}</label>
      <select id={`f-${k}`} value={form[k]} onChange={set(k)}>
        <option value="">ทั้งหมด</option>
        {items.map(([v, l]) => (
          <option key={v} value={v}>{l}</option>
        ))}
      </select>
    </div>
  );
  return (
    <>
      <form className="card" onSubmit={(e) => { e.preventDefault(); setApplied(form); }}>
        <h2>ตัวกรอง</h2>
        <div className="row">
          <div><label className="f" htmlFor="f-from">ตั้งแต่วันที่</label><input id="f-from" type="date" value={form.dateFrom} onChange={set("dateFrom")} /></div>
          <div><label className="f" htmlFor="f-to">ถึงวันที่</label><input id="f-to" type="date" value={form.dateTo} onChange={set("dateTo")} /></div>
          {select("factoryId", "โรงงานที่ทำงาน", opt.factories.map((x) => [x.id, x.name]))}
          {select("branch", "สาขาต้นสังกัด", opt.branches.map((x) => [x, x]))}
        </div>
        <div className="row">
          {select("department", "แผนก", opt.departments.map((x) => [x, x]))}
          {select("employeeId", "พนักงาน", opt.employees.map((x) => [x.id, `${x.emp_code} ${x.first_th ?? ""}${x.is_demo ? " (สาธิต)" : ""}`]))}
          {select("projectId", "โครงการ", opt.projects.map((x) => [x.id, x.name]))}
          {select("jobId", "JOB", opt.jobs.map((x) => [x.id, `JOB ${x.seq_no} ${x.name}`]))}
          {select("status", "สถานะ", Object.entries(opt.statuses))}
        </div>
        <div className="row" style={{ marginTop: 14 }}>
          <button type="submit" className="btn">แสดงผล</button>
          <a className="btn secondary" href={`/api/export.csv?${query(form)}`}>⬇️ ส่งออก CSV ตามตัวกรอง</a>
        </div>
        <div className="muted" style={{ marginTop: 8 }}>
          หน่วยรวมคือ <b>คน-ชั่วโมง</b> (พนักงาน 3 คน ทำคนละ 2 ชม. = 6 คน-ชั่วโมง) · ยอดหลักของรายงาน = ชั่วโมงอนุมัติแล้วเท่านั้น · ชั่วโมงรอตรวจแสดงแยก
        </div>
      </form>
      {loading || !d ? (
        <div className="card"><Loading error={error} /></div>
      ) : (
        <>
          <div className="kpi" style={{ marginBottom: 14 }}>
            {[[d.summary.approvedHours, "ชั่วโมง OT อนุมัติแล้วรวม (คน-ชม.)"], [d.summary.pendingHours, "ชั่วโมงรายงานแล้ว รอตรวจ (คน-ชม.)"], [d.summary.employees, "พนักงานที่ทำ OT (ไม่นับซ้ำ)"], [d.summary.pendingCount, "รายการรอตรวจ"], [d.summary.issueCount, "รายการไม่ครบ / มีปัญหา"]].map(([v, l]) => (
              <div key={l} className="k">
                <div className="v">{v}</div>
                <div className="l">{l}</div>
              </div>
            ))}
          </div>
          <Tabs value={tab} options={TABS} onChange={setTab} />
          <View key={`${tab}:${query(applied)}`} tab={tab} d={d} />
        </>
      )}
    </>
  );
}

function Bars<R extends Total>({ rows, label, wide }: { rows: R[]; label: (r: R) => string; wide?: boolean }) {
  const max = Math.max(1, ...rows.map((r) => r.approvedMinutes + r.pendingMinutes));
  if (!rows.length) return <div className="muted">ไม่มีข้อมูลในช่วงที่เลือก</div>;
  return (
    <>
      {rows.map((r) => (
        <div key={r.key} className={wide ? "bar wide" : "bar"}>
          <span className="lab" title={label(r)}>{label(r)}</span>
          <span className="track">
            {r.approvedMinutes > 0 && <i style={{ width: `${(r.approvedMinutes / max) * 100}%` }} title="อนุมัติ" />}
            {r.pendingMinutes > 0 && <i className="p" style={{ width: `${(r.pendingMinutes / max) * 100}%` }} title="รอตรวจ" />}
          </span>
          <span className="val">
            {r.approvedHours} <span className="muted">(+{r.pendingHours} รอ)</span>
          </span>
        </div>
      ))}
      <div className="muted">
        ▇ อนุมัติแล้ว &nbsp; <span className="legend-p">▇</span> รอตรวจ · หน่วย คน-ชั่วโมง
      </div>
    </>
  );
}

function View({ tab, d }: { tab: Tab; d: Dash }) {
  const [empId, setEmpId] = useState<number | null>(null);
  const [entryId, setEntryId] = useState<number | null>(null);
  const s = d.summary;
  const approvedOf = (e: Entry) => (e.status === "approved" ? hours(e.approved_minutes) : "-");
  const detail = entryId != null && <EntryDetail key={entryId} id={entryId} onClose={() => setEntryId(null)} />;

  if (tab === "factory")
    return (
      <div className="card">
        <h2>ชั่วโมง OT รวมรายโรงงาน</h2>
        <Bars rows={d.byFactory} label={(r) => r.name ?? "-"} />
        <div className="tbl" style={{ marginTop: 12 }}>
          <table>
            <thead>
              <tr><th>โรงงาน</th><th className="n">อนุมัติ (คน-ชม.)</th><th className="n">รอตรวจ</th><th className="n">ผู้ปฏิบัติงาน</th><th className="n">รายการ</th></tr>
            </thead>
            <tbody>
              {d.byFactory.map((r) => (
                <tr key={r.key}><td>{r.name}</td><td className="n"><b>{r.approvedHours}</b></td><td className="n">{r.pendingHours}</td><td className="n">{r.employees}</td><td className="n">{r.count}</td></tr>
              ))}
            </tbody>
            <tfoot>
              <tr><th>รวม</th><th className="n">{s.approvedHours}</th><th className="n">{s.pendingHours}</th><th className="n">{s.employees}</th><th className="n">{s.entries}</th></tr>
            </tfoot>
          </table>
        </div>
        <h2 className="gap">ชั่วโมงแยกตาม JOB</h2>
        <Bars wide rows={d.byJob} label={(r) => `JOB ${r.job_seq} ${r.job_name} · ${r.factory_name}`} />
      </div>
    );

  if (tab === "employee") {
    const rows = [...d.byEmployee].sort((a, b) => b.approvedMinutes - a.approvedMinutes);
    const mine = d.entries.filter((e) => e.employee_id === empId);
    return (
      <div className="card">
        <h2>มุมมองรายคน</h2>
        <div className="tbl">
          <table>
            <thead>
              <tr><th>รหัส</th><th>ชื่อ</th><th>แผนก</th><th>สาขาต้นสังกัด</th><th className="n">อนุมัติ (ชม.)</th><th className="n">รอตรวจ</th><th className="n">วันที่ทำ</th><th>โรงงาน</th><th>JOB</th></tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.key} className="click" onClick={() => { setEmpId(r.key); setEntryId(null); }}>
                  <td className="nw">{r.emp_code}{r.is_demo && <span className="muted"> (สาธิต)</span>}</td>
                  <td>{r.name}{r.nickname ? ` (${r.nickname})` : ""}</td>
                  <td>{r.department}</td>
                  <td>{r.branch}</td>
                  <td className="n"><b>{r.approvedHours}</b></td>
                  <td className="n">{r.pendingHours}</td>
                  <td className="n">{r.days}</td>
                  <td>{r.factories.join(", ")}</td>
                  <td className="muted">{r.jobs.join(", ")}</td>
                </tr>
              ))}
            </tbody>
            <tfoot>
              <tr><th colSpan={4}>รวม</th><th className="n">{s.approvedHours}</th><th className="n">{s.pendingHours}</th><th colSpan={3} /></tr>
            </tfoot>
          </table>
        </div>
        {empId != null && mine[0] && (
          <>
            <h2 className="gap">รายละเอียด {mine[0].emp_code} {mine[0].employee_name}</h2>
            {mine.map((e) => (
              <button key={e.id} type="button" className="job" onClick={() => setEntryId(e.id)}>
                <JobNo seq={e.job_seq} />
                <div className="body">
                  <div className="t">{e.job_name} <Badge status={e.status} /></div>
                  <div className="d">
                    {fmtDateStr(e.work_date)} {e.start_txt}–{e.end_txt} · {e.factory_name} · รายงาน {hours(e.reported_minutes)} / อนุมัติ {approvedOf(e)} ชม.
                  </div>
                </div>
              </button>
            ))}
          </>
        )}
        {detail}
      </div>
    );
  }

  if (tab === "matrix") {
    const m = d.matrixEmployeeDate;
    return (
      <div className="card">
        <h2>ตาราง พนักงาน × วันที่ (ชม.อนุมัติ / รอตรวจแสดงในวงเล็บ)</h2>
        <div className="tbl">
          <table>
            <thead>
              <tr>
                <th>พนักงาน</th>
                {m.dates.map((x) => (
                  <th key={x} className="n">{fmtDateStr(x).replace(/ \d{4}$/, "")}</th>
                ))}
                <th className="n">รวมอนุมัติ</th>
                <th className="n">รอตรวจ</th>
              </tr>
            </thead>
            <tbody>
              {m.rows.map((r) => (
                <tr key={r.emp_code}>
                  <td className="nw">{r.emp_code} {r.name}</td>
                  {m.dates.map((x) => {
                    const c = r.cells[x];
                    return (
                      <td key={x} className="n">
                        {c?.approved ? hours(c.approved) : ""}
                        {c?.pending ? <span className="muted"> ({hours(c.pending)})</span> : ""}
                      </td>
                    );
                  })}
                  <td className="n"><b>{hours(r.approved)}</b></td>
                  <td className="n">{hours(r.pending)}</td>
                </tr>
              ))}
            </tbody>
            <tfoot>
              <tr>
                <th>รวม</th>
                {m.dates.map((x) => (
                  <th key={x} className="n">{hours(m.rows.reduce((sum, r) => sum + (r.cells[x]?.approved ?? 0), 0))}</th>
                ))}
                <th className="n">{s.approvedHours}</th>
                <th className="n">{s.pendingHours}</th>
              </tr>
            </tfoot>
          </table>
        </div>
      </div>
    );
  }

  if (tab === "fj") {
    const names = [...new Set(d.byJob.map((j) => j.factory_name))];
    return (
      <div className="card">
        <h2>ตาราง โรงงาน × JOB (ชม.อนุมัติ)</h2>
        {names.map((f) => {
          const rows = d.byJob.filter((j) => j.factory_name === f).sort((a, b) => a.job_seq - b.job_seq);
          return (
            <div key={f}>
              <h3>{f}</h3>
              <table>
                <thead>
                  <tr><th>JOB</th><th className="n">อนุมัติ (คน-ชม.)</th><th className="n">รอตรวจ</th><th className="n">ผู้ปฏิบัติงาน</th></tr>
                </thead>
                <tbody>
                  {rows.map((r) => (
                    <tr key={r.key}><td>JOB {r.job_seq} {r.job_name}</td><td className="n"><b>{r.approvedHours}</b></td><td className="n">{r.pendingHours}</td><td className="n">{r.employees}</td></tr>
                  ))}
                </tbody>
                <tfoot>
                  <tr><th>รวม</th><th className="n">{hours(rows.reduce((sum, r) => sum + r.approvedMinutes, 0))}</th><th colSpan={2} /></tr>
                </tfoot>
              </table>
            </div>
          );
        })}
        <p><b>รวมทุกโรงงาน: {s.approvedHours} คน-ชม.</b></p>
      </div>
    );
  }

  if (tab === "trend")
    return (
      <div className="card">
        <h2>รายวัน</h2>
        <Bars rows={d.byDate} label={(r) => fmtDateStr(String(r.key))} />
        <h2 className="gap">รายสัปดาห์ (ISO)</h2>
        <Bars rows={d.byWeek} label={(r) => String(r.key)} />
        <h2 className="gap">รายเดือน</h2>
        <Bars rows={d.byMonth} label={(r) => String(r.key)} />
      </div>
    );

  if (tab === "issues")
    return (
      <div className="card">
        <h2>รายการต้องติดตาม ({d.issues.length})</h2>
        <div className="muted">ลืมจบงาน / รูปไม่ครบ / ถูกส่งกลับแก้ไข / ขอแก้เวลาย้อนหลัง — รายการเหล่านี้ไม่ถูกนับเป็นชั่วโมงอนุมัติจนกว่าจะตรวจผ่าน</div>
        <div className="tbl">
          <table>
            <thead>
              <tr><th>เลขที่</th><th>วันที่</th><th>พนักงาน</th><th>โรงงาน / JOB</th><th>สถานะ</th><th>ปัญหา</th></tr>
            </thead>
            <tbody>
              {d.issues.length === 0 && <tr><td colSpan={6} className="muted">ไม่มี</td></tr>}
              {d.issues.map((e) => (
                <tr key={e.id} className="click" onClick={() => setEntryId(e.id)}>
                  <td className="nw">{e.entry_no}</td>
                  <td className="nw">{fmtDateStr(e.work_date)}</td>
                  <td>{e.emp_code} {e.employee_name}</td>
                  <td>{e.factory_name} · JOB {e.job_seq}</td>
                  <td><Badge status={e.status} /></td>
                  <td className="bad-text">{e.issues?.join(" · ")}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {detail}
      </div>
    );

  return (
    <div className="card">
      <h2>รายการทั้งหมด ({d.entries.length})</h2>
      <div className="tbl">
        <table>
          <thead>
            <tr><th>เลขที่</th><th>วันที่</th><th>พนักงาน</th><th>สาขา</th><th>โรงงาน</th><th>JOB</th><th>เวลา</th><th className="n">รายงาน</th><th className="n">อนุมัติ</th><th>ผู้ตรวจ</th><th>สถานะ</th></tr>
          </thead>
          <tbody>
            {d.entries.map((e) => (
              <tr key={e.id} className="click" onClick={() => setEntryId(e.id)}>
                <td className="nw">{e.entry_no}</td>
                <td className="nw">{fmtDateStr(e.work_date)}</td>
                <td>{e.emp_code} {e.employee_name}</td>
                <td className="muted">{e.branch}</td>
                <td>{e.factory_name}</td>
                <td>JOB {e.job_seq} {e.job_name}</td>
                <td className="nw">{e.start_txt}–{e.end_txt}</td>
                <td className="n">{hours(e.reported_minutes)}</td>
                <td className="n"><b>{approvedOf(e)}</b></td>
                <td className="muted">หัวหน้า: {e.supervisor_approver_name || "-"}<br />HR: {e.hr_approver_name || "-"}</td>
                <td><Badge status={e.status} /></td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {detail}
    </div>
  );
}
