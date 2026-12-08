"use client";

import { useEffect, useState, type FormEvent } from "react";
import { api, errText, HOME_OF } from "@/lib/client";
import { Loading, toast, Top, useStaff } from "@/components/ui";

export default function AccountSettingsPage() {
  const me = useStaff("employee");
  const [username, setUsername] = useState("");
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [showPassword, setShowPassword] = useState(false);

  useEffect(() => { if (me) setUsername(me.login_username ?? ""); }, [me?.login_username]);
  if (!me) return <main><div className="card"><Loading /></div></main>;
  const user = me;

  async function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (user.must_change_password && !newPassword) return toast("กรุณาตั้งรหัสผ่านใหม่ก่อนเข้าใช้งาน", "err");
    if (newPassword && newPassword !== confirmPassword) return toast("รหัสผ่านใหม่ไม่ตรงกัน", "err");
    if (newPassword && newPassword.length < 10) return toast("รหัสผ่านใหม่ต้องยาวอย่างน้อย 10 ตัวอักษร", "err");
    if (username.trim() === user.login_username && !newPassword) return toast("ไม่มีข้อมูลที่เปลี่ยนแปลง", "err");
    setBusy(true);
    try {
      await api("PUT", "/api/my/credentials", {
        currentPassword,
        loginUsername: username.trim(),
        newPassword: newPassword || undefined,
      });
      toast("บันทึกการตั้งค่าบัญชีแล้ว");
      setCurrentPassword("");
      setNewPassword("");
      setConfirmPassword("");
      window.location.assign(HOME_OF[user.role]);
    } catch (e) {
      toast(errText(e), "err");
      setBusy(false);
    }
  }

  return (
    <>
      <Top title="ตั้งค่าบัญชีผู้ใช้" me={me} />
      <main className="settings-main">
        <section className="card settings-card">
          {me.must_change_password && <div className="alert warn">เพื่อความปลอดภัย กรุณาเปลี่ยนรหัสผ่านเริ่มต้นก่อนเข้าใช้งานระบบ</div>}
          <div className="settings-heading"><span className="settings-icon">⚙️</span><div><h2>ชื่อผู้ใช้และรหัสผ่าน</h2><p className="muted">บัญชี {me.first_th || me.emp_code} · {me.emp_code}</p></div></div>
          <form onSubmit={save}>
            <label className="f" htmlFor="settings-username">ชื่อผู้ใช้</label>
            <input id="settings-username" autoComplete="username" autoCapitalize="none" spellCheck={false} value={username} onChange={(e) => setUsername(e.target.value)} minLength={3} maxLength={40} required />
            <label className="f" htmlFor="settings-current">รหัสผ่านปัจจุบัน</label>
            <input id="settings-current" type="password" autoComplete="current-password" value={currentPassword} onChange={(e) => setCurrentPassword(e.target.value)} required />
            <div className="settings-section-label">เปลี่ยนรหัสผ่าน <span>เว้นว่างไว้หากต้องการเปลี่ยนเฉพาะชื่อผู้ใช้</span></div>
            <label className="f" htmlFor="settings-new">รหัสผ่านใหม่</label>
            <div className="login-password-wrap">
              <input id="settings-new" type={showPassword ? "text" : "password"} autoComplete="new-password" value={newPassword} onChange={(e) => setNewPassword(e.target.value)} minLength={10} maxLength={1024} />
              <button type="button" className="login-show" onClick={() => setShowPassword((v) => !v)}>{showPassword ? "ซ่อน" : "แสดง"}</button>
            </div>
            <label className="f" htmlFor="settings-confirm">ยืนยันรหัสผ่านใหม่</label>
            <input id="settings-confirm" type={showPassword ? "text" : "password"} autoComplete="new-password" value={confirmPassword} onChange={(e) => setConfirmPassword(e.target.value)} minLength={10} maxLength={1024} />
            <div className="settings-hint">ใช้รหัสผ่านอย่างน้อย 10 ตัวอักษร และอย่าใช้ร่วมกับบัญชีอื่น</div>
            <button className="btn" type="submit" disabled={busy || !currentPassword}>{busy ? "กำลังบันทึก…" : "บันทึกการตั้งค่า"}</button>
          </form>
        </section>
      </main>
    </>
  );
}
