"use client";
// หน้าพนักงาน (เปิดจาก LINE ผ่าน LIFF) 3 ภาษา: ผูกบัญชี · เริ่มงาน · ส่งรูป/ความคืบหน้า · จบงาน · รายการของฉัน
import { useEffect, useRef, useState, type ChangeEvent } from "react";
import Link from "next/link";
import { api, bkkDay, bkkMs, errText, fileToDataUrl, fmtDate, fmtDateStr, fmtTime, getMe, hours, setToken, uid, type Entry, type Factory, type Me, type Phase, type Project, type Status } from "@/lib/client";
import { LANG_NAMES, LANGS, normLang, tr, trErr, type Lang } from "@/lib/i18n";
import { Badge, HistoryList, JobNo, Loading, Photos, toast, useLoad } from "@/components/ui";

type Page = "home" | "start" | "progress" | "finish" | "mine";
type View = { page: "boot" } | { page: "anon" } | { page: "link"; pending: boolean } | { page: Page; entryId?: number } | { page: "detail"; entryId: number };
type T = (key: string, vars?: Record<string, string | number>) => string;
type Ctx = { t: T; lang: Lang; go: (v: View) => void; fail: (e: unknown) => void };
type Summary = { approvedHours: string; pendingHours: string; days: number };

// ส่วนของ LIFF SDK ที่หน้านี้ใช้
type Liff = { init(o: { liffId: string }): Promise<void>; isLoggedIn(): boolean; login(): void; getIDToken(): string | null; getAccessToken(): string | null; getLanguage(): string; getProfile(): Promise<{ displayName: string; pictureUrl?: string }> };
declare global {
  interface Window {
    liff?: Liff;
  }
}

/** อ่านค่าจาก URL — เปิดผ่าน liff.line.me ค่าจะมาใน liff.state ก่อน (LIFF ย้ายกลับมาเป็น query ปกติหลัง init) */
function qp(name: string): string | null {
  const s = new URLSearchParams(window.location.search);
  if (s.get(name)) return s.get(name);
  const st = s.get("liff.state");
  return st ? new URLSearchParams(st.slice(st.indexOf("?") + 1)).get(name) : null;
}
function loadLiffSdk(): Promise<Liff | null> {
  if (window.liff) return Promise.resolve(window.liff);
  return new Promise((resolve) => {
    const s = document.createElement("script");
    s.src = "https://static.line-scdn.net/liff/edge/2/sdk.js";
    s.charset = "utf-8";
    s.onload = () => resolve(window.liff ?? null);
    s.onerror = () => resolve(null);
    document.head.appendChild(s);
  });
}
const savedLang = () => {
  try {
    return localStorage.getItem("ot_lang");
  } catch {
    return null;
  }
};
const PAGES: Page[] = ["start", "progress", "finish", "mine"];
const phaseLabels = (t: T): Record<Phase, string> => ({ before: t("ph.before"), during: t("ph.during"), after: t("ph.after") });

export default function LiffPage() {
  const [lang, setLang] = useState<Lang>("th");
  const [me, setMe] = useState<Me | null>(null);
  const [view, setView] = useState<View>({ page: "boot" });
  const [idToken, setIdToken] = useState<string | null>(null);
  const [accessToken, setAccessToken] = useState<string | null>(null);
  const [linePicture, setLinePicture] = useState<string | null>(null);
  const [lineDisplayName, setLineDisplayName] = useState<string | null>(null);

  const t: T = (key, vars) => tr(lang, key, vars);
  function applyLang(l: Lang) {
    setLang(l);
    document.documentElement.lang = l;
    document.title = tr(l, "title");
    try {
      localStorage.setItem("ot_lang", l);
    } catch {
      /* จำภาษาไม่ได้ก็ยังใช้งานต่อได้ */
    }
  }
  const go = (v: View) => {
    setView(v);
    window.scrollTo(0, 0);
  };
  const fail = (e: unknown) => toast(trErr(lang, errText(e)), "err");

  useEffect(() => {
    let on = true;
    (async () => {
      // ภาษาเริ่มต้น: ?lang= (จาก rich menu) → ที่เคยเลือกในเครื่อง → ภาษาเบราว์เซอร์ → ไทย
      const urlLang = normLang(qp("lang"));
      let cur: Lang = urlLang ?? normLang(savedLang()) ?? normLang(navigator.language) ?? "th";
      const setL = (l: Lang) => {
        cur = l;
        if (on) applyLang(l);
      };
      setL(cur);
      // A profile refresh must always use the current LINE identity.
      let m = qp("syncProfile") === "1" ? null : await getMe();
      const local = ["localhost", "127.0.0.1"].includes(window.location.hostname);
      if (!m && !local) {
        // โหมด LINE จริง: ยืนยันตัวตนด้วย id token ของ LINE แล้วแลกเป็น session
        try {
          const liffId = qp("liffId") ?? (await api<{ liffId: string }>("GET", "/api/config")).liffId;
          const liff = liffId ? await loadLiffSdk() : null;
          if (liff) {
            await liff.init({ liffId });
            if (!liff.isLoggedIn()) {
              liff.login();
              return;
            }
            try {
              const profile = await liff.getProfile();
              if (on) {
                setLinePicture(profile.pictureUrl ?? null);
                setLineDisplayName(profile.displayName ?? null);
              }
            } catch {
              // ??? LIFF ??????????? profile; ?????????????????
            }
            const lineLang = normLang(liff.getLanguage());
            if (!urlLang && !savedLang() && lineLang) setL(lineLang); // ครั้งแรก: ตามภาษาแอป LINE
            const tok = liff.getIDToken();
            const access = liff.getAccessToken();
            if (on) { setIdToken(tok); setAccessToken(access); }
            const r = await api<{ linked: boolean; token?: string; status?: string; lang?: Lang | null }>("POST", "/api/auth/liff", { idToken: tok, accessToken: access });
            if (!urlLang && r.lang) setL(r.lang);
            if (r.linked && r.token) {
              setToken(r.token);
              m = await getMe();
            } else {
              if (on) setView({ page: "link", pending: r.status === "pending" });
              return;
            }
          }
        } catch (e) {
          console.warn(e);
        }
      }
      if (!on) return;
      if (!m) {
        setView({ page: "anon" });
        return;
      }
      setMe(m);
      if (!urlLang && m.lang) setL(m.lang);
      else if (urlLang && m.lang !== urlLang) api("PUT", "/api/my/lang", { lang: cur }).catch(() => {});
      const p = qp("p") as Page | null;
      let page: Page = p && PAGES.includes(p) ? p : "home";
      if (page === "start" || page === "home") {
        try {
          if (await api<Entry | null>("GET", "/api/my/current")) page = "progress";
        } catch { /* The requested screen can still load if this check fails. */ }
      }
      if (on) setView({ page });
    })();
    return () => {
      on = false;
    };
  }, []);

  function pickLang(l: Lang) {
    if (l === lang) return;
    applyLang(l);
    // แจ้งเซิร์ฟเวอร์ ให้ข้อความ LINE และ rich menu เป็นภาษาเดียวกัน
    if (me) api("PUT", "/api/my/lang", { lang: l }).catch(() => {});
  }

  const ctx: Ctx = { t, lang, go, fail };
  return (
    <>
      <header className="top liff-header">
        <h1>{t("title")}</h1>
        <div className="who">{me ? `${me.first_th ?? ""}${me.nickname ? ` (${me.nickname})` : ""} · ${me.emp_code}` : view.page === "anon" ? t("notLogged") : ""}</div>
      </header>
      <div className="langsw">
        <span className="lbl">{t("lang")}</span>
        {LANGS.map((l) => (
          <button key={l} type="button" className={l === lang ? "on" : ""} aria-pressed={l === lang} onClick={() => pickLang(l)}>
            {LANG_NAMES[l]}
          </button>
        ))}
      </div>
      <main>
        {view.page === "boot" && <div className="card"><Loading /></div>}
        {view.page === "anon" && (
          <div className="card">
            <div className="alert err">{t("notLoggedMsg")}</div>
            <Link className="btn secondary" href="/">
              {t("back")}
            </Link>
          </div>
        )}
        {view.page === "link" && <LinkForm {...ctx} accessToken={accessToken} idToken={idToken} pending={view.pending} pictureUrl={linePicture} lineDisplayName={lineDisplayName} onDefaultLang={applyLang} />}
        {view.page === "home" && <Home {...ctx} />}
        {(view.page === "start" || view.page === "mine") && me && (
          <div className="ot-start">
            <EmployeeProfile t={t} lang={lang} me={me} picture={linePicture || me.linePicture || null}
              title={t(view.page === "start" ? "start.h" : "mine.h")} />
            {view.page === "start" ? <StartGate t={t} go={go}><Roadmap step={1} t={t} /><Start {...ctx} /></StartGate> : <Mine {...ctx} />}
          </div>
        )}
        {view.page === "progress" && <Progress {...ctx} />}
        {view.page === "finish" && <Finish {...ctx} entryId={view.entryId} />}
        {view.page === "detail" && <Detail {...ctx} entryId={view.entryId} />}
      </main>
    </>
  );
}

function Roadmap({ step, t }: { step: number; t: T }) {
  return <ol className="ot-roadmap">
    {["start.h", "flow.progress", "finish.h"].map((key, i) => (
      <li key={key} aria-current={step === i + 1 ? "step" : undefined} className={step > i + 1 ? "complete" : ""}>
        <span aria-hidden="true">{i + 1}</span>{t(key)}
      </li>
    ))}
  </ol>;
}

function RunningClock({ entry, t }: { entry: Entry; t: T }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const tick = () => setNow(Date.now());
    const timer = window.setInterval(tick, 1000);
    document.addEventListener("visibilitychange", tick);
    return () => { window.clearInterval(timer); document.removeEventListener("visibilitychange", tick); };
  }, []);
  const seconds = Math.max(0, Math.floor((now - entry.started_at) / 1000));
  const time = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map(n => String(n).padStart(2, "0")).join(":");
  return <div className="ot-running"><div><strong>{t("flow.started")}</strong><div>{t("flow.elapsed")}</div></div>
    <b role="timer" aria-label={t("flow.elapsed")}>{time}</b></div>;
}

function StatusBadge({ status, t }: { status: Status; t: T }) {
  return <Badge status={status} label={t(`s.${status}`)} />;
}
function BackButton({ t, go, to = "home" }: Pick<Ctx, "t" | "go"> & { to?: Page }) {
  return (
    <button type="button" className="btn secondary" onClick={() => go({ page: to })}>
      {t("back")}
    </button>
  );
}

/** กล่องงานที่กำลังทำ */
function CurBox({ entry, t, lang }: { entry: Entry | null; t: T; lang: Lang }) {
  if (!entry) return <div className="alert info">{t("cur.none")}</div>;
  const n = (ph: Phase) => (entry.photos ?? []).filter((p) => p.phase === ph).length;
  return (
    <div className="job sel">
      <JobNo seq={entry.job_seq} />
      <div className="body">
        <div className="t">{entry.job_name}</div>
        <div className="d">
          {entry.factory_name} · {t("cur.start")} {fmtTime(entry.started_at, lang)} · <StatusBadge status={entry.status} t={t} /> · {t("cur.no")} {entry.entry_no}
        </div>
        <div className="d">
          {t("cur.photos")}: {t("ph.before")} {n("before")} · {t("ph.during")} {n("during")} · {t("ph.after")} {n("after")}
        </div>
      </div>
    </div>
  );
}

/** เลือก/ถ่ายรูป แล้วย่อก่อนเก็บไว้ส่ง พร้อมภาพตัวอย่าง */
function PhotoPicker({ id, photos, onAdd, fail }: { id: string; photos: string[]; onAdd: (urls: string[]) => void; fail: (e: unknown) => void }) {
  async function change(e: ChangeEvent<HTMLInputElement>) {
    const input = e.target;
    try {
      const urls: string[] = [];
      for (const f of Array.from(input.files ?? [])) urls.push(await fileToDataUrl(f));
      onAdd(urls);
    } catch (x) {
      fail(x);
    }
    input.value = "";
  }
  return (
    <>
      <input id={id} type="file" accept="image/*" capture="environment" onChange={change} />
      {photos.length > 0 && (
        <div className="photos" style={{ marginTop: 8 }}>
          {photos.map((d, i) => (
            <div key={i} className="ph">
              {/* eslint-disable-next-line @next/next/no-img-element -- ภาพตัวอย่างจากเครื่องผู้ใช้ (data URL) */}
              <img src={d} alt="" />
              <span>{i + 1}</span>
            </div>
          ))}
        </div>
      )}
    </>
  );
}

// ---------- ผูกบัญชี: กรอกแค่รหัส → ระบบดึงชื่อจากรายชื่อพนักงานมาให้ยืนยัน ----------
function LinkForm({ t, lang, accessToken, idToken, pending, pictureUrl, lineDisplayName, onDefaultLang }: Ctx & { accessToken: string | null; idToken: string | null; pending: boolean; pictureUrl: string | null; lineDisplayName: string | null; onDefaultLang: (lang: Lang) => void }) {
  const [code, setCode] = useState("");
  const [who, setWho] = useState<{ found: boolean; name?: string; nameEn?: string; department?: string; nationality?: string } | null>(null);
  const [requestSent, setRequestSent] = useState(pending);
  const [submitting, setSubmitting] = useState(false);
  const [msg, setMsg] = useState<{ kind: "ok" | "err" | "info"; text: string } | null>(null);
  const seq = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);

  function typing(v: string) {
    setCode(v);
    setWho(null);
    clearTimeout(timer.current);
    const n = ++seq.current;
    if (v.trim().length < 3) return;
    timer.current = setTimeout(async () => {
      try {
        const r = await api<{ found: boolean; name?: string; nameEn?: string; department?: string; nationality?: string }>("POST", "/api/auth/emp-lookup", { empCode: v.trim() });
        if (n === seq.current) {
          setWho(r);
          const nationality = (r.nationality ?? "").trim().toLowerCase();
          const suggestedLang: Lang | null = nationality.startsWith('th') || nationality.includes('\u0e44\u0e17\u0e22') ? "th"
            : nationality.startsWith('lo') || nationality.startsWith('lao') || nationality.includes('\u0e25\u0e32\u0e27') ? "lo"
            : nationality.startsWith('my') || nationality.startsWith('burmese') || nationality.includes('\u0e40\u0e21\u0e35\u0e22\u0e19\u0e21\u0e32') || nationality.includes('\u0e1e\u0e21\u0e48\u0e32') ? "my" : null;
          if (r.found && suggestedLang) onDefaultLang(suggestedLang);
        }
      } catch {
        /* ค้นไม่ได้ชั่วคราว — ผู้ใช้พิมพ์ต่อได้ */
      }
    }, 350);
  }
  async function send() {
    if (!who?.found || submitting || requestSent) return;
    setSubmitting(true);
    setMsg(null);
    try {
      await api("POST", "/api/auth/link-request", { idToken, accessToken, empCode: code.trim(), lang });
      setRequestSent(true);
    } catch (e) {
      setMsg({ kind: "err", text: trErr(lang, errText(e)) });
    } finally {
      setSubmitting(false);
    }
  }
  return (
    <section className="card link-card" aria-labelledby="link-title">
      <div className="link-intro">
        <div className="link-mark" aria-hidden="true">&#128279;</div>
        <div>
          <div className="link-eyebrow">{t("link.secure")}</div>
          <h2 id="link-title">{requestSent ? t("link.successTitle") : t("link.h")}</h2>
          <p>{requestSent ? t("link.sent") : t("link.p")}</p>
        </div>
      </div>

      <div className="link-steps" aria-label={t("link.stepsLabel")}>
        <div className="link-step active"><span>1</span><b>{t("link.stepEmployee")}</b></div>
        <div className="link-step-line" />
        <div className={`link-step${who?.found || requestSent ? " active" : ""}`}><span>2</span><b>{t("link.stepSend")}</b></div>
      </div>

      <div className="link-account">
        <div className="link-avatar">
          {pictureUrl ? (
            // eslint-disable-next-line @next/next/no-img-element -- LINE profile image returned by LIFF
            <img src={pictureUrl} alt={t("link.lineProfile")} />
          ) : <span aria-hidden="true">LINE</span>}
        </div>
        <div className="link-account-copy">
          <span>{t("link.lineProfile")}</span>
          <strong>{lineDisplayName || "LINE"}</strong>
          <small>{t("link.profileHint")}</small>
        </div>
        <span className="link-connected" aria-label={t("link.connected")}>&#10003;</span>
      </div>

      {requestSent ? (
        <div className="link-success-state" role="status" aria-live="polite">
          <div className="link-success-mark" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="m5 12.5 4.4 4.2L19 7.8" /></svg></div>
          <strong>{t("link.successTitle")}</strong>
          <p>{t("link.sent")}</p>
          {who?.found && <div className="link-success-employee"><span>{t("link.code")} ? {code}</span><b>{who.name}</b>{who.nameEn ? <span>{who.nameEn}</span> : null}</div>}
          <div className="link-success-reminder">{t("link.successHint")}</div>
        </div>
      ) : (
        <>
      <div className="link-field">
        <label className="f" htmlFor="lk-code">{t("link.code")}</label>
        <input className="link-input" id="lk-code" inputMode="numeric" autoComplete="off" placeholder={t("link.codePh")} value={code} onChange={(e) => typing(e.target.value)} aria-describedby="link-code-hint" />
        <div className="link-hint" id="link-code-hint">{t("link.inputHint")}</div>
      </div>

      <div aria-live="polite">
        {who?.found && (
          <div className="link-employee">
            <div className="link-match-heading">
              <span className="link-match-icon" aria-hidden="true">&#10003;</span>
              <span className="link-match-label">{t("link.matchTitle")}</span>
            </div>
            <div className="link-identity-group">
              <span className="link-name-mark" aria-hidden="true"><svg viewBox="0 0 24 24"><circle cx="12" cy="8" r="3.4" /><path d="M5.5 20c.5-3.6 2.7-5.6 6.5-5.6s6 2 6.5 5.6" /></svg></span>
              <div className="link-name-copy">
                <span className="link-data-label">{t("link.employeeName")}</span>
                <strong className="link-th-name">{who.name}</strong>
                {who.nameEn ? <span className="link-en-name">{who.nameEn}</span> : null}
              </div>
            </div>
            <div className="link-meta-group">
              {who.nationality ? <div className="link-meta-item"><span>{t("link.nationality")}</span><strong>{who.nationality}</strong></div> : null}
              {who.department ? <div className="link-meta-item"><span>{t("link.department")}</span><strong>{who.department}</strong></div> : null}
            </div>
          </div>
        )}
        {who && !who.found && <div className="link-not-found"><span aria-hidden="true">!</span>{t("link.notFound")}</div>}
      </div>

      <button type="button" className="btn link-submit" disabled={!who?.found || submitting} onClick={send}>
        {submitting ? t("link.sending") : t("link.send")}
      </button>
      {msg && <div className={`alert ${msg.kind} link-message`}>{msg.kind === "err" ? msg.text : t(msg.text)}</div>}
        </>
      )}
      <div className="link-footnote"><span aria-hidden="true">&#128274;</span>{t("link.privacy")}</div>
    </section>
  );
}

// ---------- หน้าหลัก ----------
function Home({ t, lang, go }: Ctx) {
  const { data, error } = useLoad(() => Promise.all([api<Entry | null>("GET", "/api/my/current"), api<Summary>("GET", "/api/my/summary")]));
  if (!data) return <div className="card"><Loading error={error} /></div>;
  const [cur, sum] = data;
  return (
    <div className="card">
      <h2>{t("home.h")}</h2>
      <CurBox entry={cur} t={t} lang={lang} />
      <div className="kpi three" style={{ marginTop: 12 }}>
        {[[sum.approvedHours, "k.ok"], [sum.pendingHours, "k.pend"], [sum.days, "k.days"]].map(([v, k]) => (
          <div key={k} className="k">
            <div className="v">{v}</div>
            <div className="l">{t(String(k))}</div>
          </div>
        ))}
      </div>
      <div className="stack" style={{ marginTop: 16 }}>
        {cur ? <button type="button" className="btn" onClick={() => go({ page: "progress" })}>{t("flow.progress")}</button>
          : <StartGate t={t}><button type="button" className="btn" onClick={() => go({ page: "start" })}>{t("btn.start")}</button></StartGate>}
        <button type="button" className="btn secondary" onClick={() => go({ page: "mine" })}>
          {t("btn.mine")}
        </button>
      </div>
    </div>
  );
}

// ---------- เริ่มงาน ----------
function EmployeeProfile({ t, lang, me, picture, title }: Pick<Ctx, "t" | "lang"> & { me: Me; picture: string | null; title: string }) {
  const [failedPicture, setFailedPicture] = useState<string | null>(null);
  const fullName = (first: string | null, last: string | null) =>
    [first, last].map(part => part?.trim()).filter(part => part && part !== "-").join(" ");
  const employeeName = fullName(me.first_th, me.last_th);
  return (
    <header className="ot-start-banner">
      <div className="ot-start-cover">
        <span className="ot-cover-mark" aria-hidden="true" />
        <div className="ot-cover-brand" lang="en">
          <strong>K GARDEN &amp; FENCE CO., LTD.</strong>
          <span>www.kgarden.co.th</span>
        </div>
      </div>
      <div className="ot-start-profile">
        <span className="ot-start-avatar">
          {picture && picture !== failedPicture
            ? <img src={picture} alt="" referrerPolicy="no-referrer" onError={() => setFailedPicture(picture)} />
            : (employeeName || me.emp_code).slice(0, 1)}
        </span>
        <dl className="ot-start-code">
          <dt>{t("link.code")}</dt><dd>{me.emp_code}</dd>
        </dl>
      </div>
      <div className="ot-start-identity">
        {employeeName && <strong lang="th">{employeeName}</strong>}
        {fullName(me.first_en, me.last_en) && <span lang="en">{fullName(me.first_en, me.last_en)}</span>}
      </div>
      <dl className="ot-start-employment">
        <div><dt>{t("link.department")}</dt><dd>{me.department || "—"}</dd></div>
        <div><dt>{t("profile.position")}</dt><dd>{me.position || "—"}</dd></div>
      </dl>
      <div className="ot-start-context">
        <h2>{title}</h2>
        <span>{fmtDate(Date.now(), lang)}</span>
      </div>
    </header>
  );
}

function StartGate({ t, go, children }: Pick<Ctx, "t"> & { go?: Ctx["go"]; children: React.ReactNode }) {
  const { data, error, reload } = useLoad(() => api<{ waiting: { entryNo: string; status: string } | null }>("GET", "/api/my/start-status"));
  const blocked = Boolean(data?.waiting);
  const refresh = useRef(reload);
  refresh.current = reload;
  useEffect(() => {
    if (!blocked) return;
    const check = () => { if (!document.hidden) refresh.current(); };
    const timer = window.setInterval(check, 5000);
    document.addEventListener("visibilitychange", check);
    return () => { window.clearInterval(timer); document.removeEventListener("visibilitychange", check); };
  }, [blocked]);
  if (!data) return <Loading error={error} />;
  if (data.waiting) return <div className="alert info" role="status">
    <strong>{data.waiting.entryNo} · {t("s." + data.waiting.status)}</strong>
    <div>{t("flow.waitSupervisor")}</div>
    {go && <button type="button" className="btn secondary" onClick={() => go({ page: "mine" })}>{t("mine.h")}</button>}
  </div>;
  return <>{children}</>;
}

function Start({ t, lang, go, fail }: Ctx) {
  const [factories, setFactories] = useState<Factory[] | null>(null);
  const [factoryId, setFactoryId] = useState<number | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [projectId, setProjectId] = useState<number | null>(null);
  const [areaId, setAreaId] = useState("");
  const [plannedEnd, setPlannedEnd] = useState("");
  const [jobId, setJobId] = useState<number | null>(null);
  const [photos, setPhotos] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const clientKey = useRef<string | null>(null);

  const endOptions = (p?: Project) => (p ? p.planned_end_options.split(",").map((x) => x.trim()).filter(Boolean) : []);
  function pickProject(list: Project[], id: number | null) {
    setProjectId(id);
    setJobId(null);
    setPlannedEnd(endOptions(list.find((p) => p.id === id))[0] ?? "");
  }
  async function pickFactory(id: number) {
    setFactoryId(id);
    setAreaId("");
    try {
      const list = await api<Project[]>("GET", `/api/projects?factoryId=${id}`);
      setProjects(list);
      pickProject(list, list[0]?.id ?? null);
    } catch (e) {
      fail(e);
    }
  }
  useEffect(() => {
    let on = true;
    api<Factory[]>("GET", "/api/factories").then(
      (list) => {
        if (!on) return;
        setFactories(list);
        if (list[0]) pickFactory(list[0].id);
      },
      (e: unknown) => on && fail(e),
    );
    return () => {
      on = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- โหลดรายชื่อโรงงานครั้งเดียวตอนเปิดหน้า
  }, []);

  const factory = factories?.find((f) => f.id === factoryId);
  const project = projects.find((p) => p.id === projectId);

  const hm = (s: string) => s.trim().replace(":", ".");

  async function start() {
    if (!factoryId || !projectId || !jobId || !photos.length) return;
    setBusy(true);
    clientKey.current ??= uid(); // ส่งซ้ำตอนเน็ตหลุดด้วยกุญแจเดิม → ไม่สร้างรายการซ้ำ
    try {
      const r = await api<Entry>("POST", "/api/entries", { factoryId, projectId, jobId, areaId: areaId ? Number(areaId) : null, plannedEnd, beforePhoto: photos[0], clientKey: clientKey.current });
      for (const [i, extra] of photos.slice(1).entries()) await api("POST", `/api/entries/${r.id}/photos`, { phase: "before", dataUrl: extra, clientKey: `${clientKey.current}:b${i}` });
      toast(t("started", { t: fmtTime(r.started_at, lang), no: r.entry_no }));
      go({ page: "progress" });
    } catch (e) {
      fail(e);
      setBusy(false);
    }
  }

  if (!factories) return <div className="card"><Loading /></div>;
  return (
    <>

      <section className="ot-start-panel">
        <h3>{t("start.workplace")}</h3>
        <div className="ot-start-fields">
          <div>
      <label className="f" htmlFor="s-factory">{t("start.factory")}</label>
      <select id="s-factory" value={factoryId ?? ""} onChange={(e) => pickFactory(Number(e.target.value))}>
        {factories.map((f) => (
          <option key={f.id} value={f.id}>{f.name}</option>
        ))}
      </select>
          </div>
          <div>
      <label className="f" htmlFor="s-project">{t("start.project")}</label>
      <select id="s-project" value={projectId ?? ""} onChange={(e) => pickProject(projects, Number(e.target.value))}>
        {projects.map((p) => (
          <option key={p.id} value={p.id}>{p.name}</option>
        ))}
      </select>
          </div>
          <div>
      <label className="f" htmlFor="s-area">{t("start.area")}</label>
      <select id="s-area" value={areaId} onChange={(e) => setAreaId(e.target.value)}>
        <option value="">{t("none")}</option>
        {(factory?.areas ?? []).map((a) => (
          <option key={a.id} value={a.id}>{a.name}</option>
        ))}
      </select>
          </div>
        </div>
      </section>
      <section className="ot-start-panel">
      {!project ? (
        <div className="muted" style={{ marginTop: 10 }}>{t("start.noProject")}</div>
      ) : (
        <>
          <h3>{t("start.end")}</h3>
          <div className="row">
            {endOptions(project).map((x) => (
              <button key={x} type="button" className={`btn secondary nw${x === plannedEnd ? " sel" : ""}`} aria-pressed={x === plannedEnd} onClick={() => setPlannedEnd(x)}>
                {hm(project.planned_start)}–{hm(x)}
                {lang === "th" ? " น." : ""}
              </button>
            ))}
          </div>
          <h3>{t("start.job")}</h3>
          <div className="ot-job-list">
          {project.jobs.filter((j) => j.active).map((j) => (
            <button key={j.id} type="button" className={`job${j.id === jobId ? " sel" : ""}`} aria-pressed={j.id === jobId} onClick={() => setJobId(j.id)}>
              <JobNo seq={j.seq_no} />
              <div className="body">
                <div className="t">{j.name}</div>
                <div className="d">{j.detail}</div>
                {j.caution && <div className="c">⚠️ {j.caution}</div>}
              </div>
            </button>
          ))}
          </div>
        </>
      )}
      </section>
      <section className="ot-start-panel ot-start-photo">
      <label className="f" htmlFor="s-photo">{t("start.photo")}</label>
      <PhotoPicker id="s-photo" photos={photos} onAdd={(u) => setPhotos((p) => [...p, ...u])} fail={fail} />
      </section>
      <div className="ot-start-actions">
        <button type="button" className="btn ok" disabled={busy || !jobId || !photos.length} onClick={start}>
          {t("start.go")}
        </button>
        <BackButton t={t} go={go} />
      </div>
    </>
  );
}

// ---------- ความคืบหน้า ----------
function Progress({ t, lang, go, fail }: Ctx) {
  const { data, error, loading, reload } = useLoad(() => api<Entry | null>("GET", "/api/my/current"));
  const files = useRef<HTMLInputElement>(null);
  const [note, setNote] = useState("");
  const [b1, setB1] = useState("");
  const [b2, setB2] = useState("");
  const [busy, setBusy] = useState(false);
  if (loading || error) return <div className="card"><Loading error={error} /></div>;
  const cur = data;

  if (!cur) return <div className="card"><div className="alert info">{t("cur.none")}</div>
    <button type="button" className="btn" onClick={() => go({ page: "start" })}>{t("start.h")}</button>
    <BackButton t={t} go={go} /></div>;

  async function save() {
    if (!cur) return;
    setBusy(true);
    try {
      for (const f of Array.from(files.current?.files ?? [])) await api("POST", `/api/entries/${cur.id}/photos`, { phase: "during", dataUrl: await fileToDataUrl(f), clientKey: uid() });
      if (note.trim()) await api("POST", `/api/entries/${cur.id}/notes`, { note: note.trim() });
      setNote("");
      if (files.current) files.current.value = "";
      toast(t("saved"));
      reload();
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  }
  async function addBreak() {
    if (!cur) return;
    const day = bkkDay(cur.started_at);
    try {
      await api("POST", `/api/entries/${cur.id}/breaks`, { startedAt: bkkMs(day, b1), endedAt: bkkMs(day, b2) });
      setB1("");
      setB2("");
      toast(t("breakSaved"));
    } catch (e) {
      fail(e);
    }
  }
  return (
    <div className="card">
      <Roadmap step={2} t={t} />
      <RunningClock entry={cur} t={t} />
      <h2>{t("progress.h")}</h2>
      <CurBox entry={cur} t={t} lang={lang} />
      <label className="f" htmlFor="p-photo">{t("progress.photo")}</label>
      <input id="p-photo" ref={files} type="file" accept="image/*" capture="environment" multiple />
      <label className="f" htmlFor="p-note">{t("progress.note")}</label>
      <textarea id="p-note" placeholder={t("progress.notePh")} value={note} onChange={(e) => setNote(e.target.value)} />
      <details className="ot-break"><summary>{t("progress.break")}</summary>
      <div className="row">
        <input type="time" aria-label={t("sum.start")} value={b1} onChange={(e) => setB1(e.target.value)} />
        <input type="time" aria-label={t("sum.end")} value={b2} onChange={(e) => setB2(e.target.value)} />
        <button type="button" className="btn sm secondary" disabled={!cur || !b1 || !b2} onClick={addBreak}>
          {t("progress.addBreak")}
        </button>
      </div>
      </details>
      <div className="stack" style={{ marginTop: 16 }}>
        <button type="button" className="btn" disabled={!cur || busy} onClick={save}>
          {t("save")}
        </button>
        <button type="button" className="btn ok" disabled={busy} onClick={() => go({ page: "finish" })}>
          {t("finish.h")}
        </button>
        <BackButton t={t} go={go} />
      </div>
    </div>
  );
}

// ---------- จบงาน ----------
type Preview = { started_at: number; ended_at: number; break_minutes: number; reported_minutes: number; reported_hours: string };
function Finish({ t, lang, go, fail, entryId }: Ctx & { entryId?: number }) {
  // entryId = แก้ไขรายการที่ถูกส่งกลับแล้วส่งตรวจใหม่ · ไม่ระบุ = งานที่กำลังทำ
  const { data, error, loading } = useLoad(() => (entryId ? api<Entry>("GET", `/api/entries/${entryId}`) : api<Entry | null>("GET", "/api/my/current")));
  const [photos, setPhotos] = useState<string[]>([]);
  const [result, setResult] = useState<"done" | "partial" | "blocked" | null>(null);
  const [done, setDone] = useState("");
  const [pend, setPend] = useState("");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [busy, setBusy] = useState(false);
  const finKey = useRef<string | null>(null);
  if (loading || error) return <div className="card"><Loading error={error} /></div>;
  const cur = data;

  if (!cur) return <div className="card"><div className="alert info">{t("cur.none")}</div>
    <button type="button" className="btn" onClick={() => go({ page: "start" })}>{t("start.h")}</button>
    <BackButton t={t} go={go} /></div>;

  async function showPreview() {
    if (!cur) return toast(t("err.noCur"), "err");
    if (!result) return toast(t("err.noResult"), "err");
    if (!photos.length && !(cur.photos ?? []).some((p) => p.phase === "after")) return toast(t("err.noAfter"), "err");
    try {
      setPreview(await api<Preview>("POST", `/api/entries/${cur.id}/preview-finish`, {}));
    } catch (e) {
      fail(e);
    }
  }
  async function submit() {
    if (!cur) return;
    setBusy(true);
    finKey.current ??= uid();
    try {
      for (const [i, extra] of photos.slice(1).entries()) await api("POST", `/api/entries/${cur.id}/photos`, { phase: "after", dataUrl: extra, clientKey: `${finKey.current}:a${i}` });
      const r = await api<Entry>("POST", `/api/entries/${cur.id}/finish`, { result, noteDone: done, notePending: pend, afterPhoto: photos[0], clientKey: finKey.current });
      toast(t("submitted", { no: r.entry_no, h: hours(r.reported_minutes) }));
      go({ page: "mine" });
    } catch (e) {
      fail(e);
      setBusy(false);
    }
  }
  const results: ["done" | "partial" | "blocked", string][] = [["done", "✅ "], ["partial", "🟡 "], ["blocked", "⛔ "]];
  return (
    <div className="card">
      {!entryId && <><Roadmap step={3} t={t} /><RunningClock entry={cur} t={t} /></>}
      <h2>{t("finish.h")}</h2>
      <CurBox entry={cur} t={t} lang={lang} />
      <label className="f" htmlFor="f-photo">{t("finish.photo")}</label>
      <PhotoPicker id="f-photo" photos={photos} onAdd={(u) => setPhotos((p) => [...p, ...u])} fail={fail} />
      <span className="f">{t("finish.result")}</span>
      <div className="row results">
        {results.map(([r, icon]) => (
          <button key={r} type="button" className={`btn secondary${r === result ? " sel" : ""}`} aria-pressed={r === result} onClick={() => setResult(r)}>
            <span aria-hidden="true">{icon}</span>
            {t(`res.${r}`)}
          </button>
        ))}
      </div>
      <label className="f" htmlFor="f-done">{t("finish.done")}</label>
      <textarea id="f-done" value={done} onChange={(e) => setDone(e.target.value)} />
      <label className="f" htmlFor="f-pend">{t("finish.pend")}</label>
      <textarea id="f-pend" value={pend} onChange={(e) => setPend(e.target.value)} />
      <div className="stack" style={{ marginTop: 16 }}>
        <button type="button" className="btn" onClick={showPreview}>
          {t("finish.preview")}
        </button>
        {preview && result && (
          <div>
            <div className="alert info">
              <b>{t("sum.check")}</b>
              <br />
              {t("sum.start")} {fmtTime(preview.started_at, lang)} → {t("sum.end")} {fmtTime(preview.ended_at, lang)}
              <br />
              {t("sum.break", { m: preview.break_minutes })}
              <br />
              <span className="big">{t("sum.hours", { h: preview.reported_hours })}</span> {t("sum.min", { m: preview.reported_minutes })}
              <br />
              {t("sum.result")}: {t(`res.${result}`)}
              <br />
              <span className="muted">{t("sum.note")}</span>
            </div>
            <button type="button" className="btn ok" disabled={busy} onClick={submit}>
              {t("finish.submit")}
            </button>
          </div>
        )}
        <BackButton t={t} go={go} to={entryId ? "mine" : "progress"} />
      </div>
    </div>
  );
}

// ---------- รายการของฉัน ----------
const approvedText = (e: Entry, t: T) => (e.status === "approved" ? `${hours(e.approved_minutes)} ${t("hr")}` : "-");
function Mine({ t, lang, go }: Ctx) {
  const { data, error } = useLoad(() => Promise.all([api<Entry[]>("GET", "/api/my/entries"), api<Summary>("GET", "/api/my/summary")]));
  if (!data) return <div className="card"><Loading error={error} /></div>;
  const [list, sum] = data;
  const days = new Map<string, Entry[]>();
  for (const entry of [...list].sort((a, b) => b.work_date.localeCompare(a.work_date) || b.started_at - a.started_at)) {
    const group = days.get(entry.work_date);
    if (group) group.push(entry);
    else days.set(entry.work_date, [entry]);
  }
  return (
    <div className="my-ot">
      <dl className="my-ot-summary">
        <div><dt>{t("mine.approvedTotal")}</dt><dd>{sum.approvedHours} <small>{t("hr")}</small></dd></div>
        <div><dt>{t("mine.pendingTotal")}</dt><dd>{sum.pendingHours} <small>{t("hr")}</small></dd></div>
      </dl>
      {!list.length && <div className="card muted">{t("mine.empty")}</div>}
      {Array.from(days, ([day, entries]) => (
        <section key={day} className="my-ot-day">
          <h3>{fmtDateStr(day, lang)}</h3>
          {entries.map(e => (
            <button key={e.id} type="button" className="my-ot-entry" onClick={() => go({ page: "detail", entryId: e.id })}>
              <span className="my-ot-row"><span className="my-ot-meta">JOB {e.job_seq} · {e.entry_no}</span><StatusBadge status={e.status} t={t} /></span>
              <strong>{e.job_name}</strong>
              <span>{e.factory_name} · {fmtTime(e.started_at, lang)}{e.ended_at && ` – ${fmtTime(e.ended_at, lang)}`}</span>
              <span className="my-ot-hours">
                <span>{t("mine.reported")} <b>{e.reported_minutes == null ? "—" : hours(e.reported_minutes) + " " + t("hr")}</b></span>
                <span>{t("mine.approved")} <b>{approvedText(e, t)}</b></span>
                <span aria-hidden="true" className="my-ot-arrow">›</span>
              </span>
              {e.needs_review && <span className="bad-text">{t("detail.review")}</span>}
            </button>
          ))}
        </section>
      ))}
      <BackButton t={t} go={go} />
    </div>
  );
}

function Detail({ t, lang, go, fail, entryId }: Ctx & { entryId: number }) {
  const { data: e, error, reload } = useLoad(() => api<Entry>("GET", `/api/entries/${entryId}`), entryId);
  const [reason, setReason] = useState("");
  const [s, setS] = useState("");
  const [en, setEn] = useState("");
  if (!e) return <div className="card"><Loading error={error} /></div>;

  async function timeFix() {
    if (!e) return;
    const day = bkkDay(e.started_at);
    try {
      await api("POST", `/api/entries/${e.id}/time-fix`, { userStartedAt: bkkMs(day, s), userEndedAt: bkkMs(day, en), reason });
      toast(t("tf.sent"));
      setReason("");
      reload();
    } catch (x) {
      fail(x);
    }
  }
  return (
    <div className="my-ot my-ot-detail">
      <section className="card">
        <div className="my-ot-row"><span className="my-ot-meta">{e.entry_no}</span><StatusBadge status={e.status} t={t} /></div>
        <h2>JOB {e.job_seq} · {e.job_name}</h2>
        <div>{e.factory_name} · {e.project_name}</div>
        <div>{fmtDateStr(e.work_date, lang)} · {fmtTime(e.started_at, lang)}{e.ended_at && ` – ${fmtTime(e.ended_at, lang)}`}</div>
        <dl className="my-ot-summary">
          <div><dt>{t("mine.reported")}</dt><dd>{e.reported_minutes == null ? "—" : hours(e.reported_minutes) + " " + t("hr")}</dd></div>
          <div><dt>{t("mine.approved")}</dt><dd>{approvedText(e, t)}</dd></div>
        </dl>
      {e.needs_review && (
        <div className="alert err">
          {t("detail.review")}: {e.review_reason}
        </div>
      )}
      <div>
        {t("detail.result")}: {e.result ? t(`res.${e.result}`) : "-"} · {e.note_done}
        {e.note_pending && (
          <>
            <br />
            {t("detail.pending")}: {e.note_pending}
          </>
        )}
      </div>
      </section>
      <section className="card">
        <h2>{t("mine.evidence")}</h2>
        <Photos entry={e} labels={phaseLabels(t)} />
      </section>
      <section className="card">
        <h2>{t("detail.history")}</h2>
      <HistoryList rows={e.history ?? []} fmt={(ms) => `${fmtDate(ms, lang)} ${fmtTime(ms, lang)}`} minutesLabel={t("minutes")} />
      </section>
      {(e.status === "returned" || e.status === "working") && (
        <section className="card">
          <label className="f" htmlFor="tf-reason">{t("tf.label")}</label>
          <input id="tf-reason" placeholder={t("tf.reasonPh")} value={reason} onChange={(x) => setReason(x.target.value)} />
          <div className="row" style={{ marginTop: 6 }}>
            <input type="time" aria-label={t("sum.start")} value={s} onChange={(x) => setS(x.target.value)} />
            <input type="time" aria-label={t("sum.end")} value={en} onChange={(x) => setEn(x.target.value)} />
          </div>
          <button type="button" className="btn warn" style={{ marginTop: 12 }} onClick={timeFix}>
            {t("tf.go")}
          </button>
        </section>
      )}
      <div className="stack" style={{ marginTop: 16 }}>
        {e.status === "returned" && (
          <button type="button" className="btn" onClick={() => go({ page: "finish", entryId: e.id })}>
            {t("resubmit")}
          </button>
        )}
        <BackButton t={t} go={go} to="mine" />
      </div>
    </div>
  );
}
