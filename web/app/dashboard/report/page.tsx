"use client";
import { useState } from "react";
import { api, bkkDay, fmtDateStr, hours, type Entry } from "@/lib/client";
import { Badge, Loading, Photos, Top, useLoad, useStaff } from "@/components/ui";

type ReportEntry = Entry & { position: string | null };
const departmentOf = (e: ReportEntry) => e.department || "ไม่ระบุแผนก";
const positionOf = (e: ReportEntry) => e.position || "ไม่ระบุตำแหน่ง";
const personOf = (e: ReportEntry) => [e.emp_code, e.employee_name].filter(Boolean).join(" · ") || String(e.employee_id);

function groups(rows: ReportEntry[], key: (e: ReportEntry) => string) {
  const grouped = new Map<string, ReportEntry[]>();
  for (const row of rows) {
    const name = key(row);
    if (!grouped.has(name)) grouped.set(name, []);
    grouped.get(name)!.push(row);
  }
  return [...grouped].sort(([a], [b]) => a.localeCompare(b, "th", { numeric: true }));
}

function totals(rows: ReportEntry[]) {
  let approved = 0, pending = 0;
  for (const row of rows) {
    if (row.status === "approved") approved += row.approved_minutes ?? 0;
    if (row.status === "pending" || row.status === "pending_hr") pending += row.reported_minutes ?? 0;
  }
  return { approved: hours(approved), pending: hours(pending) };
}

function GroupSummary({ label, rows }: { label: string; rows: ReportEntry[] }) {
  const sum = totals(rows);
  return <summary><strong>{label}</strong><span>{rows.length} รายการ · อนุมัติ {sum.approved} ชม. · รอตรวจ {sum.pending} ชม.</span></summary>;
}

function Picker({ label, value, options, change }: { label: string; value: string; options: string[]; change: (s: string) => void }) {
  return <label>{label}<select value={value} onChange={e => change(e.target.value)}>
    <option value="">ทั้งหมด</option>{options.map(s => <option key={s}>{s}</option>)}
  </select></label>;
}

export default function ReportPage() {
  const me = useStaff("executive");
  return <><Top title="สรุป OT แบบละเอียด" me={me}><a className="toplink" href="/dashboard">Dashboard ผู้บริหาร</a></Top>
    <main className="wide ot-report">{me && <Report />}</main></>;
}

function Report() {
  const today = bkkDay(Date.now());
  const [from, setFrom] = useState(today.slice(0, 8) + "01");
  const [to, setTo] = useState(today);
  const [department, setDepartment] = useState("");
  const [position, setPosition] = useState("");
  const [person, setPerson] = useState("");
  const query = new URLSearchParams();
  if (from) query.set("dateFrom", from);
  if (to) query.set("dateTo", to);
  const dates = query.toString();
  const invalid = Boolean(from && to && from > to);
  const { data, error } = useLoad(() => invalid ? Promise.resolve([]) : api<ReportEntry[]>("GET", "/api/dashboard/detail-report?" + dates), dates);
  const rows = data ?? [];
  const departments = groups(rows, departmentOf);
  const byDept = rows.filter(e => !department || departmentOf(e) === department);
  const byPosition = byDept.filter(e => !position || positionOf(e) === position);
  const shown = byPosition.filter(e => !person || personOf(e) === person);
  const sum = totals(shown);
  function resetPeople() { setDepartment(""); setPosition(""); setPerson(""); }
  return <>
    <section className="card report-filters">
      <label>ตั้งแต่วันที่<input type="date" value={from} onChange={e => { setFrom(e.target.value); resetPeople(); }} /></label>
      <label>ถึงวันที่<input type="date" value={to} onChange={e => { setTo(e.target.value); resetPeople(); }} /></label>
      <Picker label="แผนก" value={department} options={departments.map(([d]) => d)} change={d => { setDepartment(d); setPosition(""); setPerson(""); }} />
      <Picker label="ตำแหน่ง" value={position} options={groups(byDept, positionOf).map(([p]) => p)} change={p => { setPosition(p); setPerson(""); }} />
      <Picker label="พนักงาน" value={person} options={groups(byPosition, personOf).map(([n]) => n)} change={setPerson} />
      <button type="button" className="btn secondary" onClick={() => { setFrom(""); setTo(""); resetPeople(); }}>ดูทั้งหมด</button>
    </section>
    {invalid ? <p className="alert err">วันที่เริ่มต้องไม่เกินวันที่สิ้นสุด</p> : !data ? <Loading error={error} /> : <>
      <section className="card"><h2>ยอดรวมตามตัวกรอง</h2><div className="kpi">
        {[[sum.approved,"คน-ชั่วโมงอนุมัติแล้ว"],[sum.pending,"คน-ชั่วโมงรอตรวจ"],[new Set(shown.map(e => e.employee_id)).size,"พนักงาน (คน)"],[shown.length,"รายการ OT"]].map(([v,l]) =>
          <div className="k" key={l}><div className="v">{v}</div><div className="l">{l}</div></div>)}
      </div></section>
      {!shown.length && <p className="card">ไม่มีรายการ OT ตามตัวกรองที่เลือก</p>}
      {groups(shown, departmentOf).map(([dept, team]) => <details key={dept} open className="card report-group">
        <GroupSummary label={dept} rows={team} />
        {groups(team, positionOf).map(([title, staff]) => <details open className="report-role" key={title}>
          <GroupSummary label={title} rows={staff} />
          {groups(staff, personOf).map(([name, entries]) => <details className="report-person" key={name}>
            <GroupSummary label={name} rows={entries} />
            {entries.map(e => <article className="report-entry" key={e.id}>
              <strong>{fmtDateStr(e.work_date)} · {e.start_txt}–{e.end_txt}</strong> <Badge status={e.status} />
              <div>{e.entry_no} · JOB {e.job_seq} {e.job_name}</div>
              <div>{e.factory_name} · {e.project_name}</div>
              <p>รายงาน {e.reported_minutes == null ? "—" : hours(e.reported_minutes)} ชม. · อนุมัติ {e.status === "approved" ? hours(e.approved_minutes) : "—"} ชม.</p>
              {e.photos?.length ? <Photos entry={e} /> : <div className="muted">ไม่มีรูปหลักฐาน</div>}
            </article>)}
          </details>)}
        </details>)}
      </details>)}
    </>}
  </>;
}
