"use client";
// รายละเอียดรายการ OT แบบย่อ (ใช้ในแดชบอร์ด) — ดูอย่างเดียว
import { api, fmtDate, fmtTime, hours, RESULT_TH, type Entry } from "@/lib/client";
import { Badge, HistoryList, Loading, Photos, useLoad } from "./ui";

export function EntryDetail({ id, onClose }: { id: number; onClose: () => void }) {
  const { data: e, error } = useLoad(() => api<Entry>("GET", `/api/entries/${id}`), id);
  if (!e) return <div className="card"><Loading error={error} /></div>;
  return (
    <div className="card" style={{ marginTop: 12 }}>
      <h2>
        {e.entry_no} <Badge status={e.status} />
      </h2>
      <div>
        {e.first_th} {e.last_th} · {e.emp_code} · {e.factory_name} · JOB {e.job_seq} {e.job_name}
      </div>
      <div className="muted">
        {fmtDate(e.started_at)} {fmtTime(e.started_at)} → {fmtTime(e.ended_at)} · รายงาน {hours(e.reported_minutes)} ชม. · อนุมัติ {e.approved_minutes != null ? hours(e.approved_minutes) : "-"} ชม.
      </div>
      <div>
        ผล: {RESULT_TH[e.result ?? ""] ?? "-"} · {e.note_done}
      </div>
      <div style={{ marginTop: 8 }}>
        <Photos entry={e} />
      </div>
      <h3>ประวัติอนุมัติ</h3>
      <HistoryList rows={e.history ?? []} fmt={(ms) => `${fmtDate(ms)} ${fmtTime(ms)}`} />
      <button type="button" className="btn sm secondary" style={{ marginTop: 12 }} onClick={onClose}>
        ปิด
      </button>
    </div>
  );
}
