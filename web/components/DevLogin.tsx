"use client";
// ล็อกอินสาธิต: ใช้ได้เฉพาะโหมดพัฒนาและเปิดจากเครื่องนี้เอง (API ตอบ 404 ในกรณีอื่น → ไม่แสดงอะไร)
import { api, errText, HOME_OF, ROLE_TH, setToken, type Role } from "@/lib/client";
import { toast, useLoad } from "./ui";

type DevUser = { emp_code: string; first_th: string | null; nickname: string | null; role: Role; is_demo: boolean };

export function DevLogin() {
  const { data: users } = useLoad(() => api<DevUser[]>("GET", "/api/dev/users"));
  if (!users?.length) return null;
  async function login(u: DevUser) {
    try {
      const r = await api<{ token: string }>("POST", "/api/dev/login", { empCode: u.emp_code });
      setToken(r.token);
      window.location.assign(HOME_OF[u.role]);
    } catch (e) {
      toast(errText(e), "err");
    }
  }
  return (
    <div className="card">
      <h2>เข้าใช้ในฐานะ (สาธิต)</h2>
      <p className="muted">ของจริงพนักงานจะเข้าผ่าน LINE (LIFF) โดยอัตโนมัติหลังผูกบัญชีและผู้ดูแลรับรองแล้ว หน้านี้ใช้ทดลองบทบาทต่าง ๆ</p>
      <div className="stack">
        {users.map((u) => (
          <button key={u.emp_code} type="button" className="btn secondary" onClick={() => login(u)}>
            {ROLE_TH[u.role]} · {u.first_th}
            {u.nickname ? ` (${u.nickname})` : ""} · {u.emp_code}
            {u.is_demo ? " · สาธิต" : ""}
          </button>
        ))}
      </div>
    </div>
  );
}
