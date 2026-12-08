"use client";

import { useEffect, useState, type FormEvent } from "react";
import { api, errText, getMe, HOME_OF, setToken, type Me } from "@/lib/client";

export function LoginForm() {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [busy, setBusy] = useState(false);
  const [ready, setReady] = useState(false);
  const [error, setError] = useState("");
  const [signedIn, setSignedIn] = useState<Me | null>(null);

  useEffect(() => {
    let alive = true;
    getMe().then((me) => {
      if (!alive) return;
      if (me && me.role !== "employee") {
        window.location.replace(me.must_change_password ? "/settings?required=1" : HOME_OF[me.role]);
      } else {
        setSignedIn(me);
        setReady(true);
      }
    });
    return () => { alive = false; };
  }, []);

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    setBusy(true);
    setError("");
    try {
      const res = await api<{ token: string; mustChangePassword: boolean }>("POST", "/api/auth/login", { username, password });
      setToken(res.token);
      const me: Me | null = await getMe();
      window.location.assign(res.mustChangePassword ? "/settings?required=1" : me ? HOME_OF[me.role] : "/");
    } catch (e) {
      setError(errText(e) === "กรุณาเข้าสู่ระบบ" ? "ชื่อผู้ใช้หรือรหัสผ่านไม่ถูกต้อง" : errText(e));
      setBusy(false);
    }
  }

  async function switchAccount() {
    try { await api("POST", "/api/logout"); } catch { /* clear the local account even if the API is offline */ }
    setToken(null);
    setSignedIn(null);
  }

  return (
    <div className="login-shell">
      <section className="login-card">
        <div className="login-brand-mark" aria-hidden="true">OT</div>
        <div className="login-eyebrow">KG FACILITY · OT MANAGEMENT</div>
        <h1>ยินดีต้อนรับ</h1>
        <p className="login-subtitle">เข้าสู่ระบบบริหารและอนุมัติ OT ของพนักงาน</p>

        {signedIn?.role === "employee" && <div className="login-current-session"><span>ตอนนี้เข้าใช้ในฐานะพนักงานผ่าน LINE อยู่</span><button type="button" onClick={switchAccount}>ออกจากบัญชีนี้</button></div>}

        {!ready ? <div className="login-loading"><span className="login-spinner" /> กำลังตรวจสอบสถานะบัญชี</div> : (
          <form onSubmit={submit}>
            <label className="login-label" htmlFor="login-user">ชื่อผู้ใช้</label>
            <input id="login-user" className="login-input" autoComplete="username" autoCapitalize="none" spellCheck={false} value={username} onChange={(e) => setUsername(e.target.value)} placeholder="กรอกชื่อผู้ใช้" required />
            <label className="login-label" htmlFor="login-password">รหัสผ่าน</label>
            <div className="login-password-wrap">
              <input id="login-password" className="login-input" type={showPassword ? "text" : "password"} autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} placeholder="กรอกรหัสผ่าน" required />
              <button type="button" className="login-show" onClick={() => setShowPassword((v) => !v)}>{showPassword ? "ซ่อน" : "แสดง"}</button>
            </div>
            {error && <div className="login-error" role="alert">{error}</div>}
            <button className="login-submit" type="submit" disabled={busy || !username || !password}>{busy ? <><span className="login-spinner light" /> กำลังเข้าสู่ระบบ</> : "เข้าสู่ระบบ"}</button>
          </form>
        )}

        <div className="login-divider"><span>สำหรับพนักงาน</span></div>
        <a className="login-line-link" href="/liff"><span className="login-line-icon">L</span><span><b>เข้าใช้งานผ่าน LINE</b><small>สำหรับบันทึกเวลาและรายการ OT</small></span><span className="login-arrow">›</span></a>
        <footer className="login-footer">หากยังไม่มีบัญชีผู้ใช้ กรุณาติดต่อ HR หรือผู้ดูแลระบบ</footer>
      </section>
      <aside className="login-side-note"><span>การทำงานที่ดี</span><b>เริ่มต้นจากทีมที่ดูแลกัน</b><small>ติดตามคำขอ OT และการอนุมัติได้ในที่เดียว</small></aside>
    </div>
  );
}
