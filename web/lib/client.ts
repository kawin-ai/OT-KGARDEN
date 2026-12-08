// ตัวช่วยฝั่งเบราว์เซอร์: เรียก API, รูปแบบวันที่/เวลา (เวลาไทย), ย่อรูปก่อนส่ง
import type { Lang } from "./i18n";

const TZ = "Asia/Bangkok";

export type Role = "employee" | "supervisor" | "executive" | "hr" | "admin";
export type Status = "working" | "pending" | "pending_hr" | "approved" | "returned" | "rejected";
export type Phase = "before" | "during" | "after";

export type Me = {
  id: number;
  emp_code: string;
  role: Role;
  first_th: string | null;
  last_th: string | null;
  first_en: string | null;
  last_en: string | null;
  position: string | null;
  nickname: string | null;
  department: string | null;
  branch: string | null;
  is_demo: boolean;
  login_username: string | null;
  must_change_password: boolean;
  lang: Lang | null;
  linePicture?: string | null;
  supervisorFactories: number[];
  supervisorDepartments: string[];
};

export type HistoryRow = {
  id: number;
  action: string;
  from_status: string | null;
  to_status: string | null;
  reason: string | null;
  old_minutes: number | null;
  new_minutes: number | null;
  created_at: number;
  actor_name: string | null;
  actor_code: string;
};

/** รายการ OT — ฟิลด์ส่วนล่างมีเฉพาะบางเส้นทาง (รายละเอียด / รายงาน) */
export type Entry = {
  id: number;
  entry_no: string;
  employee_id: number;
  factory_id: number;
  job_id: number;
  work_date: string;
  planned_start: string | null;
  planned_end: string | null;
  started_at: number;
  ended_at: number | null;
  user_started_at: number | null;
  user_ended_at: number | null;
  status: Status;
  result: "done" | "partial" | "blocked" | null;
  note_done: string | null;
  note_pending: string | null;
  reported_minutes: number | null;
  approved_minutes: number | null;
  needs_review: boolean;
  review_reason: string | null;
  locked: boolean;
  job_seq: number;
  job_name: string;
  factory_name: string;
  project_name: string;
  area_name?: string | null;
  emp_code?: string;
  first_th?: string | null;
  last_th?: string | null;
  nickname?: string | null;
  department?: string | null;
  branch?: string | null;
  is_demo?: boolean;
  employee_name?: string;
  start_txt?: string;
  end_txt?: string;
  issues?: string[];
  photos?: { id: number; phase: Phase }[];
  breaks?: { id: number; started_at: number; ended_at: number | null }[];
  notes?: { id: number; note: string; created_at: number }[];
  history?: HistoryRow[];
  supervisor_approver_name?: string | null;
  supervisor_approver_code?: string | null;
  hr_approver_name?: string | null;
  hr_approver_code?: string | null;
};

export type Factory = { id: number; code: string; name: string; active: boolean; areas: { id: number; name: string }[] };
export type Job = { id: number; project_id: number; seq_no: number; name: string; detail: string | null; caution: string | null; sort_order: number; active: boolean };
export type Project = {
  id: number;
  factory_id: number | null;
  factory_name: string | null;
  name: string;
  date_start: string | null;
  date_end: string | null;
  planned_start: string;
  planned_end_options: string;
  ot_window_start: string | null;
  ot_window_end: string | null;
  break_mode: "reported" | "none";
  rounding: string;
  is_template: boolean;
  active: boolean;
  jobs: Job[];
};

export class ApiError extends Error {
  status: number;
  constructor(message: string, status: number) {
    super(message);
    this.status = status;
  }
}

export function setToken(token: string | null) {
  try {
    if (token) localStorage.setItem("ot_token", token);
    else localStorage.removeItem("ot_token");
  } catch {
    /* โหมดส่วนตัวของบางเบราว์เซอร์เขียน localStorage ไม่ได้ — ยังมีคุกกี้ใช้แทน */
  }
}

/** เรียก API (ส่ง ArrayBuffer = ส่งไฟล์ดิบ) — ผิดพลาดจะ throw ApiError พร้อมข้อความจากเซิร์ฟเวอร์ */
export async function api<T = unknown>(method: string, path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = {};
  const raw = body instanceof ArrayBuffer;
  if (body !== undefined && !raw) headers["Content-Type"] = "application/json";
  let token: string | null = null;
  try {
    token = localStorage.getItem("ot_token");
  } catch {
    /* ใช้คุกกี้แทน */
  }
  if (token) headers.Authorization = `Bearer ${token}`;
  const res = await fetch(path, { method, headers, body: body === undefined ? undefined : raw ? body : JSON.stringify(body), credentials: "same-origin" });
  const isJson = (res.headers.get("content-type") ?? "").includes("json");
  const data: unknown = isJson ? await res.json() : await res.text();
  if (!res.ok) {
    const msg = isJson && data && typeof data === "object" && "error" in data ? String((data as { error: unknown }).error) : `ผิดพลาด ${res.status}`;
    throw new ApiError(msg, res.status);
  }
  return data as T;
}

export async function getMe(): Promise<Me | null> {
  try {
    return await api<Me>("GET", "/api/me");
  } catch {
    return null;
  }
}

export const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

// ไทย: วันที่ พ.ศ. · ลาว/เมียนมา: ตัวเลข วัน/เดือน/ปี ค.ศ. (ไม่พึ่งชื่อเดือนของเครื่อง ซึ่งบางรุ่นไม่มี)
const fDateTh = new Intl.DateTimeFormat("th-TH-u-ca-buddhist", { timeZone: TZ, day: "numeric", month: "short", year: "numeric" });
const fDateNum = new Intl.DateTimeFormat("en-GB", { timeZone: TZ, day: "numeric", month: "numeric", year: "numeric" });
const fTime = new Intl.DateTimeFormat("en-GB", { timeZone: TZ, hour: "2-digit", minute: "2-digit", hour12: false });
const fDay = new Intl.DateTimeFormat("sv-SE", { timeZone: TZ });

export function fmtDate(ms: number | null | undefined, lang: Lang = "th"): string {
  return ms ? (lang === "th" ? fDateTh : fDateNum).format(new Date(ms)) : "-";
}
export function fmtTime(ms: number | null | undefined, lang: Lang = "th"): string {
  return ms ? fTime.format(new Date(ms)).replace(":", ".") + (lang === "th" ? " น." : "") : "-";
}
/** "YYYY-MM-DD" → "7 ธ.ค. 2569" */
export function fmtDateStr(iso: string | null | undefined, lang: Lang = "th"): string {
  if (!iso) return "-";
  const [y, m, d] = iso.split("-").map(Number);
  return (lang === "th" ? fDateTh : fDateNum).format(new Date(Date.UTC(y, m - 1, d, 12)));
}
/** นาที → ชั่วโมงทศนิยม 2 ตำแหน่ง */
export function hours(min: number | null | undefined): string {
  return min == null ? "-" : (Math.round((min / 60) * 100) / 100).toFixed(2);
}
/** "HH:MM" ของเวลา (เวลาไทย) สำหรับ <input type="time"> */
export function hhmm(ms: number | null | undefined): string {
  return ms ? fTime.format(new Date(ms)) : "";
}
/** วันที่ (เวลาไทย) ของเวลา ms เป็น "YYYY-MM-DD" */
export function bkkDay(ms: number): string {
  return fDay.format(new Date(ms));
}
/** วันที่ + "HH:MM" ตามเวลาไทย → epoch ms (ไม่กรอกเวลา = null) */
export function bkkMs(day: string, time: string): number | null {
  return time ? new Date(`${day}T${time}:00+07:00`).getTime() : null;
}

export function uid(): string {
  return typeof crypto !== "undefined" && crypto.randomUUID ? crypto.randomUUID() : `${Date.now()}${Math.random()}`;
}

/** ย่อรูปก่อนส่ง (ด้านยาวสุด 1280px, JPEG 0.8) ลดขนาดและเวลาส่งบนมือถือ */
export function fileToDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    const url = URL.createObjectURL(file);
    img.onload = () => {
      const max = 1280;
      let { width: w, height: h } = img;
      if (Math.max(w, h) > max) {
        const k = max / Math.max(w, h);
        w = Math.round(w * k);
        h = Math.round(h * k);
      }
      const c = document.createElement("canvas");
      c.width = w;
      c.height = h;
      c.getContext("2d")?.drawImage(img, 0, 0, w, h);
      URL.revokeObjectURL(url);
      resolve(c.toDataURL("image/jpeg", 0.8));
    };
    img.onerror = () => {
      URL.revokeObjectURL(url);
      reject(new Error("อ่านรูปไม่ได้"));
    };
    img.src = url;
  });
}

export const ROLE_TH: Record<Role, string> = { employee: "พนักงาน", supervisor: "หัวหน้าแผนก", executive: "ผู้บริหาร", hr: "HR", admin: "ผู้ดูแลระบบ" };
export const STATUS_TH: Record<Status, string> = { working: "กำลังทำงาน", pending: "รอหัวหน้าแผนก", pending_hr: "รอ HR อนุมัติ", approved: "อนุมัติแล้ว", returned: "ส่งกลับแก้ไข", rejected: "ไม่อนุมัติ" };
export const RESULT_TH: Record<string, string> = { done: "เสร็จแล้ว", partial: "ทำได้บางส่วน", blocked: "ติดปัญหา" };
export const PHASE_TH: Record<Phase, string> = { before: "ก่อน", during: "ระหว่าง", after: "หลัง" };
/** หน้าแรกของแต่ละบทบาท */
export const HOME_OF: Record<Role, string> = { employee: "/liff", supervisor: "/supervisor", executive: "/dashboard", hr: "/admin", admin: "/admin" };
