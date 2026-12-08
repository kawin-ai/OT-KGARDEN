"use client";
import { type ReviewCounts, ReviewBadge, refreshReviewCounts } from "@/components/ReviewCounts";

import { EmployeeReview, type ClaimedEmployee } from "@/components/EmployeeReview";
import { LineProfile } from "@/components/LineProfile";
// หน้าหัวหน้า: รายการรอตรวจของโรงงานที่รับผิดชอบ → อนุมัติ / ปรับชั่วโมง / ส่งกลับ / ไม่อนุมัติ / แก้เวลาตามหลักฐาน
import { Fragment, useState } from "react";
import { api, bkkDay, bkkMs, errText, fmtDate, fmtDateStr, fmtTime, hhmm, hours, RESULT_TH, type Entry, type Me } from "@/lib/client";
import { Badge, HistoryList, Loading, Photos, toast, useLoad } from "@/components/ui";

type Tab = "pending" | "pending_hr" | "returned" | "working" | "approved" | "all";
const SUPERVISOR_TABS: [Tab, string][] = [["pending", "รอหัวหน้า"], ["returned", "ส่งกลับแก้ไข"], ["working", "กำลังทำ / ลืมจบ"], ["approved", "อนุมัติแล้ว"], ["all", "ทั้งหมด"]];
const HR_TABS: [Tab, string][] = [["pending_hr", "รอ HR อนุมัติ"], ["pending", "รอหัวหน้าแผนก"], ["returned", "ส่งกลับแก้ไข"], ["working", "กำลังทำ / ลืมจบ"], ["approved", "อนุมัติแล้ว"], ["all", "ทั้งหมด"]];

export function ApprovalPanel({ me, linePanel, counts }: { me: Me; counts: ReviewCounts; linePanel?: React.ReactNode }) {
  const [kind, setKind] = useState<"ot" | "line" | "history">("ot");
  const [tab, setTab] = useState<Tab>(me.role === "hr" ? "pending_hr" : "pending");
  const [openId, setOpenId] = useState<number | null>(null);
  const statuses = me.role === "supervisor" ? SUPERVISOR_TABS : HR_TABS;
  return <div className="approval-layout">
    <nav className="approval-nav" aria-label="เมนูงานรออนุมัติ">
      <h2>คำขอ OT</h2>
      {statuses.map(([key, label]) => (
        <button key={key} type="button" aria-pressed={kind === "ot" && tab === key} onClick={() => {
          setKind("ot");
          setTab(key);
          setOpenId(null);
        }}>{label}{(key === "pending" || key === "pending_hr" || key === "working") && <ReviewBadge count={counts[key]} />}</button>
      ))}
      <button className="approval-line" type="button" aria-pressed={kind === "line"} onClick={() => setKind("line")}>ผูกบัญชี LINE<ReviewBadge count={counts.line} /></button>
      <button type="button" aria-pressed={kind === "history"} onClick={() => setKind("history")}>ประวัติการผูกบัญชี LINE</button>
    </nav>
    <section className="approval-results">
      {kind === "history" ? <LineHistory /> : kind === "line" ? linePanel ?? <LineApproval /> : <>
        <h2>คำขอ OT · {statuses.find(([key]) => key === tab)?.[1]}</h2>
        <Queue key={tab} tab={tab} me={me} openId={openId} setOpenId={setOpenId} />
      </>}
    </section>
  </div>;
}
function Queue({ tab, me, openId, setOpenId }: { tab: Tab; me: Me; openId: number | null; setOpenId: (id: number | null) => void }) {
  const { data: rows, error, reload } = useLoad(() => api<Entry[]>("GET", `/api/review/queue?status=${tab}`), tab);
  if (!rows) return <div className="card"><Loading error={error} /></div>;
  return (
    <>
      {rows.length === 0 && <div className="card muted">ไม่มีรายการ</div>}
      {rows.map((e) => (
        <Fragment key={e.id}>
        <button type="button" className="card click" aria-expanded={openId === e.id} onClick={() => setOpenId(openId === e.id ? null : e.id)}>
          <div style={{ display: "flex", gap: 10, alignItems: "center" }}>
            <div className="no" style={{ padding: "8px 10px" }}>JOB {e.job_seq}</div>
            <div style={{ flex: 1, minWidth: 0 }}>
              <b>{e.employee_name}</b>
              {e.nickname ? ` (${e.nickname})` : ""} · {e.emp_code}
              {e.is_demo ? " · สาธิต" : ""}
              <br />
              <span className="muted">
                {e.factory_name} · {e.job_name}
                <br />
                {fmtDateStr(e.work_date)} {e.start_txt}–{e.end_txt} · รายงาน <b>{hours(e.reported_minutes)}</b> ชม.
                {e.approved_minutes != null && <> · อนุมัติ <b>{hours(e.approved_minutes)}</b> ชม.</>}
              </span>
            </div>
            <Badge status={e.status} />
          </div>
          {!!e.issues?.length && <div className="alert err" style={{ margin: "8px 0 0" }}>⚠️ {e.issues.join(" · ")}</div>}
        </button>
        {openId === e.id && <Review id={e.id} me={me} onClose={() => setOpenId(null)} onDecided={() => { setOpenId(null); reload(); }} />}
        </Fragment>
      ))}
    </>
  );
}

function Review({ id, me, onClose, onDecided }: { id: number; me: Me; onClose: () => void; onDecided: () => void }) {
  const { data: e, error, reload } = useLoad(() => api<Entry>("GET", `/api/entries/${id}`), id);
  const [reason, setReason] = useState("");
  const [adjust, setAdjust] = useState("");
  const [times, setTimes] = useState<{ s: string; e: string } | null>(null);
  const [timeReason, setTimeReason] = useState("");
  const [reopenReason, setReopenReason] = useState("");
  const [busy, setBusy] = useState(false);
  if (!e) return <div className="card"><Loading error={error} /></div>;
  const mine = e.employee_id === me.id;
  const start = times?.s ?? hhmm(e.started_at);
  const end = times?.e ?? hhmm(e.ended_at);
  const breakMin = (e.breaks ?? []).reduce((sum, b) => sum + (b.ended_at ? Math.floor((b.ended_at - b.started_at) / 60000) : 0), 0);

  async function decide(action: string, why: string) {
    if (!e) return;
    if (action === "adjust" && adjust.trim() === "") return toast("กรอกจำนวนนาทีที่รับรองก่อน", "err");
    setBusy(true);
    try {
      await api("POST", `/api/entries/${e.id}/decide`, { action, reason: why, approvedMinutes: action === "adjust" ? Number(adjust) : undefined });
      toast("บันทึกผลการตรวจแล้ว");
      refreshReviewCounts();
      onDecided();
    } catch (x) {
      toast(errText(x), "err");
      setBusy(false);
    }
  }
  async function saveTimes() {
    if (!e) return;
    const day = bkkDay(e.started_at);
    try {
      await api("POST", `/api/entries/${e.id}/set-times`, { startedAt: bkkMs(day, start), endedAt: bkkMs(day, end), reason: timeReason });
      toast("แก้เวลาแล้ว");
      setTimes(null);
      setTimeReason("");
      reload();
    } catch (x) {
      toast(errText(x), "err");
    }
  }
  return (
    <div className="card">
      <h2>
        {e.entry_no} <Badge status={e.status} />
      </h2>
      <table className="kv">
        <tbody>
          <tr>
            <th scope="row">พนักงาน</th>
            <td>
              {e.first_th} {e.last_th}
              {e.nickname ? ` (${e.nickname})` : ""} · {e.emp_code} · {e.department} · สาขา {e.branch ?? "-"}
            </td>
          </tr>
          <tr>
            <th scope="row">โรงงาน / งาน</th>
            <td>
              {e.factory_name} · {e.project_name} · <b>JOB {e.job_seq} {e.job_name}</b>
              {e.area_name ? ` · ${e.area_name}` : ""}
            </td>
          </tr>
          <tr>
            <th scope="row">เวลาตามแผน</th>
            <td>{e.planned_start ?? "-"}–{e.planned_end ?? "-"}</td>
          </tr>
          <tr>
            <th scope="row">เวลาที่ระบบบันทึก</th>
            <td>
              {fmtDate(e.started_at)} {fmtTime(e.started_at)} → {fmtTime(e.ended_at)} · พัก {breakMin} นาที
            </td>
          </tr>
          {(e.user_started_at || e.user_ended_at) && (
            <tr>
              <th scope="row">เวลาที่ผู้ใช้แจ้ง</th>
              <td className="bad-text">
                {fmtTime(e.user_started_at)} → {fmtTime(e.user_ended_at)} (ต่างจากเวลาระบบ ต้องตรวจสอบ)
              </td>
            </tr>
          )}
          <tr>
            <th scope="row">ชั่วโมงที่รายงาน</th>
            <td className="big">
              {hours(e.reported_minutes)} ชม. ({e.reported_minutes ?? "-"} นาที)
            </td>
          </tr>
          {e.approved_minutes != null && (
            <tr>
              <th scope="row">ชั่วโมงที่อนุมัติ</th>
              <td className="big ok-text">{hours(e.approved_minutes)} ชม.</td>
            </tr>
          )}
          <tr>
            <th scope="row">ผล</th>
            <td>
              {RESULT_TH[e.result ?? ""] ?? "-"}
              <br />
              {e.note_done}
              {e.note_pending && (
                <>
                  <br />
                  <b>ค้าง:</b> {e.note_pending}
                </>
              )}
            </td>
          </tr>
          {!!e.notes?.length && (
            <tr>
              <th scope="row">ความคืบหน้า</th>
              <td>
                {e.notes.map((n) => (
                  <div key={n.id}>
                    {fmtTime(n.created_at)} {n.note}
                  </div>
                ))}
              </td>
            </tr>
          )}
          {e.needs_review && (
            <tr>
              <th scope="row">ต้องตรวจสอบ</th>
              <td className="bad-text">{e.review_reason}</td>
            </tr>
          )}
        </tbody>
      </table>
      <div className="row" style={{ marginTop: 10 }}>
        <div><b>รูปก่อน</b><Photos entry={e} phase="before" /></div>
        <div><b>ระหว่าง</b><Photos entry={e} phase="during" /></div>
        <div><b>รูปหลัง</b><Photos entry={e} phase="after" /></div>
      </div>
      <h2 className="gap">ประวัติ</h2>
      <HistoryList rows={e.history ?? []} fmt={(ms) => `${fmtDate(ms)} ${fmtTime(ms)}`} detailed />

      {mine && <div className="alert err">นี่คือรายการ OT ของคุณเอง — ไม่สามารถตรวจรับรองได้</div>}
      {((me.role === "supervisor" && e.status === "pending") || (me.role === "hr" && e.status === "pending_hr")) && !mine && (
        <>
          <h2 className="gap">ตัดสิน</h2>
          <label className="f" htmlFor="rv-reason">เหตุผล (บังคับเมื่อส่งกลับ / ไม่อนุมัติ / ปรับชั่วโมง)</label>
          <input id="rv-reason" value={reason} onChange={(x) => setReason(x.target.value)} />
          <label className="f" htmlFor="rv-adj">ปรับนาทีที่รับรอง (ถ้าต่างจากที่รายงาน — ค่าเดิมถูกเก็บในประวัติ)</label>
          <input id="rv-adj" type="number" inputMode="numeric" min={0} placeholder={String(e.reported_minutes ?? "")} value={adjust} onChange={(x) => setAdjust(x.target.value)} />
          <div className="stack" style={{ marginTop: 14 }}>
            <div className="row">
              <button type="button" className="btn ok" disabled={busy} onClick={() => decide("approve", reason)}>{me.role === "hr" ? "✅ อนุมัติ OT" : "✅ อนุมัติส่ง HR"} · {hours(e.reported_minutes)} ชม.</button>
              <button type="button" className="btn warn" disabled={busy} onClick={() => decide("adjust", reason)}>✏️ ปรับชั่วโมงแล้วอนุมัติ</button>
            </div>
            <div className="row">
              <button type="button" className="btn secondary" disabled={busy} onClick={() => decide("return", reason)}>↩️ ส่งกลับแก้ไข</button>
              <button type="button" className="btn bad" disabled={busy} onClick={() => decide("reject", reason)}>⛔ ไม่อนุมัติ</button>
            </div>
          </div>
        </>
      )}
      {!e.locked && !mine && me.role !== "executive" && (
        <>
          <h2 className="gap">แก้เวลาระบบตามหลักฐาน (หัวหน้า)</h2>
          <div className="row">
            <input type="time" aria-label="เวลาเริ่ม" value={start} onChange={(x) => setTimes({ s: x.target.value, e: end })} />
            <input type="time" aria-label="เวลาจบ" value={end} onChange={(x) => setTimes({ s: start, e: x.target.value })} />
          </div>
          <label className="f" htmlFor="rv-treason">เหตุผล</label>
          <input id="rv-treason" value={timeReason} onChange={(x) => setTimeReason(x.target.value)} />
          <button type="button" className="btn secondary" style={{ marginTop: 12 }} onClick={saveTimes}>บันทึกเวลาใหม่ (เก็บค่าเดิมในประวัติ)</button>
        </>
      )}
      {e.status === "approved" && ["admin", "hr"].includes(me.role) && (
        <>
          <label className="f" htmlFor="rv-reopen">ปลดล็อกเพื่อแก้ไข (ผู้ดูแล) — ต้องตรวจรับรองใหม่</label>
          <input id="rv-reopen" placeholder="เหตุผล" value={reopenReason} onChange={(x) => setReopenReason(x.target.value)} />
          <button type="button" className="btn warn" style={{ marginTop: 12 }} disabled={busy} onClick={() => decide("reopen", reopenReason)}>🔓 ปลดล็อก</button>
        </>
      )}
      <button type="button" className="btn secondary" style={{ marginTop: 12 }} onClick={onClose}>ปิด</button>
    </div>
  );
}

type LineLinkRequest = ClaimedEmployee & {
  picture_url: string | null;
  id: number;
  display_name: string | null;
  claimed_emp_code: string | null;
  claimed_first_th: string | null;
  claimed_nickname: string | null;
  claimed_department: string | null;
  status: string;
  requested_at: number;
};

function LineApproval() {
  const { data: rows, error, reload } = useLoad(() => api<LineLinkRequest[]>("GET", "/api/admin/line-accounts"));
  const [busyId, setBusyId] = useState<number | null>(null);
  async function decide(id: number, action: "verify" | "reject", empCode?: string) {
    setBusyId(id);
    try {
      await api("POST", `/api/admin/line-accounts/${id}/verify`, { action, empCode });
      refreshReviewCounts();
      toast(action === "verify" ? "รับรองการผูกบัญชีแล้ว" : "ปฏิเสธคำขอแล้ว");
      reload();
    } catch (e) {
      toast(errText(e), "err");
    } finally {
      setBusyId(null);
    }
  }
  if (!rows) return <div className="card"><Loading error={error} /></div>;
  const pending = rows.filter((r) => r.status === "pending");
  return (
    <section className="card">
      <h2>คำขอผูกบัญชี LINE</h2>
      <p className="muted">หัวหน้าแผนกตรวจได้เฉพาะพนักงานในแผนกที่ดูแล · HR ตรวจได้ทุกแผนก</p>
      {!pending.length && <div className="alert">ตอนนี้ไม่มีคำขอที่รอตรวจ</div>}
      <div className="stack">
        {pending.map((r) => (
          <article key={r.id} className="card line-request">
            <header className="line-request-head">
              <LineProfile name={r.display_name} picture={r.picture_url} />
              <div><strong>รอรับรอง</strong><div className="muted">ส่งคำขอ {fmtDate(r.requested_at)} {fmtTime(r.requested_at)}</div></div>
            </header>
            <EmployeeReview employee={r} />
            <div className="row">
                <button type="button" className="btn ok" disabled={busyId === r.id || !r.claimed_emp_code} onClick={() => decide(r.id, "verify", r.claimed_emp_code ?? undefined)}>✅ รับรอง</button>
                <button type="button" className="btn bad" disabled={busyId === r.id} onClick={() => decide(r.id, "reject")}>ปฏิเสธ</button>
            </div>
          </article>
        ))}
      </div>
    </section>
  );
}

type LineHistoryRow = LineLinkRequest & {
  verified_at: number | null;
  emp_code: string | null;
  first_th: string | null;
  line_user_id: string;
};

function LineHistory() {
  const { data, error } = useLoad(() => Promise.all([
    api<LineHistoryRow[]>("GET", "/api/admin/line-accounts"),
    api<{ department: string | null; position: string | null }[]>("GET", "/api/review/employee-positions"),
  ]));
  const [status, setStatus] = useState<"verified" | "rejected">("verified");
  const [department, setDepartment] = useState("");
  const [position, setPosition] = useState("");
  if (!data) return <Loading error={error} />;
  const [rows, catalog] = data;

  const history = rows.filter(row => row.status === status);
  const dept = (r: LineHistoryRow) => r.claimed_department?.trim() || "ไม่ระบุแผนก";
  const job = (r: LineHistoryRow) => r.claimed_position?.trim() || "ไม่ระบุตำแหน่ง";
  const options = (values: string[]) => [...new Set(values)].sort((a, b) => a.localeCompare(b, "th"));
  const departments = options([...catalog.map(row => row.department || "ไม่ระบุแผนก"), ...history.map(dept)]);
  const positionsIn = (d: string) => catalog
    .filter(row => !d || (row.department || "ไม่ระบุแผนก") === d)
    .flatMap(row => row.position ? [row.position] : []);
  const scoped = history.filter(r => !department || dept(r) === department);
  const visible = scoped.filter(r => !position || job(r) === position)
    .sort((a, b) => (b.verified_at ?? b.requested_at) - (a.verified_at ?? a.requested_at));
  return <section className="card">
    <h2>ประวัติการผูกบัญชี LINE</h2>
    <div className="row">
      <label>สถานะ<select value={status} onChange={e => {
        setStatus(e.target.value === "rejected" ? "rejected" : "verified");
        setDepartment(""); setPosition("");
      }}>
        <option value="verified">ผูกบัญชีแล้ว</option><option value="rejected">ปฏิเสธแล้ว</option>
      </select></label>
      <label>แผนก<select value={department} onChange={e => { setDepartment(e.target.value); setPosition(""); }}>
        <option value="">ทุกแผนก</option>{departments.map(d => <option key={d}>{d}</option>)}
      </select></label>
      <label>ตำแหน่ง<select value={position} onChange={e => setPosition(e.target.value)}>
        <option value="">ทุกตำแหน่ง</option>{options([...positionsIn(department), ...scoped.map(job)]).map(j => <option key={j}>{j}</option>)}
      </select></label>
    </div>
    {!visible.length && <p className="muted">ไม่มีประวัติตามที่เลือก</p>}
    {(department ? [department] : options(visible.map(dept))).map(d => {
      const members = visible.filter(r => dept(r) === d);
      return <section key={d}>
        <h3>{d} · {members.length} รายการ</h3>
        {options([...positionsIn(d), ...members.map(job)]).filter(j => !position || position === j).map(j => {
          const group = members.filter(r => job(r) === j);
          if (!group.length) return <div className="line-history-group muted" key={j}>{j} · 0 รายการ</div>;
          return <details className="line-history-group" key={j}>
            <summary>{j} · {group.length} รายการ</summary>
            {group.map(r => <article key={r.id} className="card line-request">
              <header className="line-request-head">
                <LineProfile name={r.display_name} picture={r.picture_url} />
                <div><strong>{status === "verified" ? "ผูกบัญชีแล้ว" : "ปฏิเสธแล้ว"}</strong>
                  {r.verified_at && <div className="muted">ตรวจเมื่อ {fmtDate(r.verified_at)} {fmtTime(r.verified_at)}</div>}
                  <div className="muted">ส่งคำขอ {fmtDate(r.requested_at)}</div>
                </div>
              </header>
              <EmployeeReview employee={r} />
              {r.emp_code && <div>ผูกกับ {r.emp_code} {r.first_th}</div>}
              <details><summary>ดู LINE User ID</summary><small>{r.line_user_id}</small></details>
            </article>)}
          </details>;
        })}
      </section>;
    })}
  </section>;
}
