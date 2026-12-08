"use client";
// ชิ้นส่วนที่ใช้ร่วมกันทุกหน้า: แถบหัว, ป้ายสถานะ, แจ้งเตือนมุมล่าง, ตัวโหลดข้อมูล, รูปหลักฐาน
import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { api, errText, getMe, HOME_OF, PHASE_TH, ROLE_TH, setToken, STATUS_TH, type Entry, type HistoryRow, type Me, type Phase, type Role, type Status } from "@/lib/client";

// ---------- แจ้งเตือนมุมล่าง ----------
type Toast = { msg: string; kind: "ok" | "err"; n: number };
let current: Toast | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

export function toast(msg: string, kind: "ok" | "err" = "ok") {
  current = { msg, kind, n: (current?.n ?? 0) + 1 };
  clearTimeout(timer);
  timer = setTimeout(() => {
    current = null;
    emit();
  }, 3500);
  emit();
}
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
};
export function Toaster() {
  const t = useSyncExternalStore(subscribe, () => current, () => null);
  if (!t) return null;
  return (
    <div className={`toast alert ${t.kind}`} role="status" aria-live="polite">
      {t.msg}
    </div>
  );
}

// ---------- โหลดข้อมูลจาก API ----------
/** โหลดข้อมูลตอนเปิดหน้าและทุกครั้งที่ key เปลี่ยน · reload() = โหลดใหม่ */
export function useLoad<T>(loader: () => Promise<T>, key: string | number = 0) {
  const [state, setState] = useState<{ data: T | null; error: string | null; key: string | number | null }>({ data: null, error: null, key: null });
  const [tick, setTick] = useState(0);
  const fn = useRef(loader);
  useEffect(() => {
    fn.current = loader;
  });
  useEffect(() => {
    let on = true;
    fn.current().then(
      (data) => on && setState({ data, error: null, key }),
      (e: unknown) => on && setState({ data: null, error: errText(e), key }),
    );
    return () => {
      on = false;
    };
  }, [key, tick]);
  // ข้อมูลของ key ก่อนหน้าไม่ถือเป็นข้อมูลของ key นี้ (กันแสดงของเก่าค้างตอนสลับแท็บ)
  const fresh = state.key === key;
  return { data: fresh ? state.data : null, error: fresh ? state.error : null, loading: !fresh, reload: () => setTick((n) => n + 1) };
}

/** ตรวจว่าล็อกอินแล้วและมีสิทธิ์ตามบทบาทขั้นต่ำ — ไม่ผ่านจะพากลับหน้าแรก */
const RANK: Record<Role, number> = { employee: 1, supervisor: 2, executive: 4, hr: 4, admin: 4 };
export function useStaff(min: Role): Me | null {
  const [me, setMe] = useState<Me | null>(null);
  useEffect(() => {
    let on = true;
    getMe().then((m) => {
      if (!on) return;
      if (!m || RANK[m.role] < RANK[min]) window.location.replace("/");
      else setMe(m);
    });
    return () => {
      on = false;
    };
  }, [min]);
  return me;
}

// ---------- โครงหน้า ----------
export function Top({ title, me, children }: { title: ReactNode; me?: Me | null; children?: ReactNode }) {
  async function logout() {
    try {
      await api("POST", "/api/logout");
    } catch {
      /* ออกจากระบบฝั่งเครื่องต่อได้ */
    }
    setToken(null);
    window.location.replace("/");
  }
  return (
    <header className="top">
      <h1>{title}</h1>
      {children}
      {me && (
        <div className="who">
          <span>
            {me.first_th} · {me.emp_code} · {ROLE_TH[me.role]}
          </span>
          {me.login_username && <a className="toplink" href="/settings">ตั้งค่าบัญชี</a>}
          {me.role !== "employee" && (
            <a className="toplink" href={HOME_OF[me.role] === window.location.pathname ? "/" : HOME_OF[me.role]}>
              {HOME_OF[me.role] === window.location.pathname ? "หน้าแรก" : "หน้าของฉัน"}
            </a>
          )}
          <button type="button" className="toplink" onClick={logout}>
            ออกจากระบบ
          </button>
        </div>
      )}
    </header>
  );
}

export function Badge({ status, label }: { status: Status; label?: string }) {
  return <span className={`badge s-${status}`}>{label ?? STATUS_TH[status] ?? status}</span>;
}

export function Tabs<T extends string>({ value, options, onChange }: { value: T; options: [T, string][]; onChange: (v: T) => void }) {
  return (
    <div className="tabs" role="tablist">
      {options.map(([v, label]) => (
        <button key={v} type="button" role="tab" aria-selected={v === value} className={v === value ? "on" : ""} onClick={() => onChange(v)}>
          {label}
        </button>
      ))}
    </div>
  );
}

export function Loading({ error }: { error?: string | null }) {
  return error ? <div className="alert err">{error}</div> : <div className="loading-state" role="status" aria-live="polite"><span className="loading-hourglass" aria-hidden="true">&#9203;</span><span className="muted">กำลังโหลด…</span></div>;
}

/** ป้ายเลข JOB สีกรมท่า */
export function JobNo({ seq }: { seq: number }) {
  return (
    <div className="no">
      JOB<b>{seq}</b>
    </div>
  );
}

/** รูปหลักฐานของรายการ (กดเปิดรูปเต็มในแท็บใหม่) — เลือกเฉพาะช่วงได้ */
export function Photos({ entry, phase, labels = PHASE_TH }: { entry: Entry; phase?: Phase; labels?: Record<Phase, string> }) {
  const list = (entry.photos ?? []).filter((p) => !phase || p.phase === phase);
  if (!list.length) return <div className="muted">ไม่มี</div>;
  return (
    <div className="photos">
      {list.map((p) => (
        <a key={p.id} className="ph" href={`/api/photos/${p.id}`} target="_blank" rel="noreferrer">
          {/* eslint-disable-next-line @next/next/no-img-element -- รูปหลักฐานมาจาก API ที่ต้องล็อกอิน ใช้ตัวปรับรูปของ Next ไม่ได้ */}
          <img src={`/api/photos/${p.id}`} alt={`รูป${labels[p.phase]}ทำงาน`} loading="lazy" />
          {!phase && <span>{labels[p.phase]}</span>}
        </a>
      ))}
    </div>
  );
}

/** ประวัติการตรวจ/แก้ไขของรายการ */
export function HistoryList({ rows, fmt, minutesLabel = "นาที", detailed = false }: { rows: HistoryRow[]; fmt: (ms: number) => string; minutesLabel?: string; detailed?: boolean }) {
  if (!rows.length) return <div className="muted">-</div>;
  const actionLabel: Record<string, string> = { supervisor_approved: "หัวหน้าแผนกอนุมัติส่ง HR", approved: "HR อนุมัติ OT", adjust: "ปรับชั่วโมง", return: "ส่งกลับแก้ไข", returned: "ส่งกลับแก้ไข", reject: "ไม่อนุมัติ", rejected: "ไม่อนุมัติ", set_times: "แก้เวลา", reopen: "ปลดล็อก" };
  const statusLabel: Record<string, string> = { pending: "รอหัวหน้าแผนก", pending_hr: "รอ HR", approved: "อนุมัติแล้ว", returned: "ส่งกลับแก้ไข", rejected: "ไม่อนุมัติ" };
  return (
    <>
      {rows.map((h) => (
        <div key={h.id} className="muted">
          {fmt(h.created_at)} · {h.actor_name}
          {detailed && ` (${h.actor_code})`} · {h.action === "approve" && h.to_status === "pending_hr" ? "หัวหน้าแผนกอนุมัติส่ง HR" : actionLabel[h.action] ?? h.action}
          {detailed && ` ${statusLabel[h.from_status ?? ""] ?? h.from_status ?? ""} → ${statusLabel[h.to_status ?? ""] ?? h.to_status ?? ""}`}
          {h.reason && ` · ${h.reason}`}
          {h.new_minutes != null && ` · ${h.old_minutes}→${h.new_minutes} ${minutesLabel}`}
        </div>
      ))}
    </>
  );
}
