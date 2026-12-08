// จัดการ rich menu 3 ภาษาของ LINE OA (ชุดเดียวกับระบบเก่า ย้ายมาใช้กับฐานข้อมูลใหม่) — รันจากโฟลเดอร์ ot-next:
//   node --env-file=.env scripts/richmenu.mjs <คำสั่ง>
//   status        ดูสถานะ (อ่านอย่างเดียว)
//   upload        สร้าง rich menu ไทย/ลาว/เมียนมา + อัปโหลดภาพ (ยังไม่มีใครเห็น จนกว่าจะ link หรือ live)
//   link [userId] ผูกเมนูให้ผู้ใช้คนเดียวตามภาษาที่เลือก (ไม่ระบุ = ทุกคนที่เคยทักบอท)
//   live          เปิดใช้จริง: ตั้งเมนูไทยเป็นค่าเริ่มต้นของ OA
//   off           ปิด: เลิกค่าเริ่มต้น + ถอดเมนูรายคนทั้งหมด
// ลิงก์ในเมนูชี้ไป LIFF (https://liff.line.me/<LIFF_ID>) จึงไม่ต้อง upload ใหม่ตอนสลับระบบ — ต้อง upload ใหม่เมื่อเปลี่ยน LIFF_ID หรือแก้ภาพเท่านั้น
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const LANGS = ["th", "lo", "my"];
const labels = JSON.parse(readFileSync(join(root, "richmenu", "labels.json"), "utf8"));
const token = process.env.LINE_CHANNEL_ACCESS_TOKEN;
if (!token) {
  console.error("ยังไม่ได้ตั้ง LINE_CHANNEL_ACCESS_TOKEN (รันด้วย node --env-file=.env ...)");
  process.exit(1);
}
const liffUrl = (path = "") => (process.env.LIFF_ID ? `https://liff.line.me/${process.env.LIFF_ID}${path}` : `${process.env.OT_BASE_URL ?? ""}/liff/${path}`);

// ค่าที่ระบบจำ (id ของเมนู, ภาษาของผู้ใช้) อยู่ใน Postgres ของ docker compose
const psql = (sql) => execFileSync("docker", ["compose", "exec", "-T", "db", "sh", "-c", 'psql -v ON_ERROR_STOP=1 -qAt -U "$POSTGRES_USER" -d "$POSTGRES_DB"'], { cwd: root, encoding: "utf8", input: sql }).trim();
const esc = (v) => "'" + String(v).replace(/'/g, "''") + "'";
const getSetting = (k) => psql(`SELECT value FROM settings WHERE key = ${esc(k)};`) || null;
const setSetting = (k, v) => psql(`INSERT INTO settings(key, value) VALUES (${esc(k)}, ${esc(v)}) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value;`);
const prefs = () => psql("SELECT line_user_id, lang FROM line_prefs;").split("\n").filter(Boolean).map((l) => { const [line_user_id, lang] = l.split("|"); return { line_user_id, lang }; });

const API = "https://api.line.me/v2/bot";
async function call(method, url, body, type = "application/json") {
  const headers = { Authorization: `Bearer ${token}`, ...(body ? { "Content-Type": type } : {}) };
  const r = await fetch(url, { method, headers, body: body && type === "application/json" ? JSON.stringify(body) : body });
  const txt = await r.text();
  if (!r.ok) throw new Error(`${method} ${url.replace(/^https:\/\/[^/]+/, "")} → ${r.status} ${txt}`);
  try { return JSON.parse(txt); } catch { return {}; }
}

/** โครง rich menu 2500×1686: ปุ่มงาน 4 ช่อง (1250×700) + แถบภาษา 3 ช่อง (สูง 286) — ต้องตรงกับ richmenu/richmenu.html */
const alias = (l) => `kg-ot-${l}`;
function menuDef(lang) {
  const t = labels[lang];
  const uri = (p, label) => ({ type: "uri", label, uri: liffUrl(`?p=${p}&lang=${lang}`) });
  const box = (x, y, width, height, action) => ({ bounds: { x, y, width, height }, action });
  return {
    size: { width: 2500, height: 1686 }, selected: true, name: `kg-ot-${lang}`, chatBarText: t.chatBar,
    areas: [
      box(0, 0, 1250, 700, uri("start", t.btnStart)), box(1250, 0, 1250, 700, uri("progress", t.btnProgress)),
      box(0, 700, 1250, 700, uri("finish", t.btnFinish)), box(1250, 700, 1250, 700, uri("mine", t.btnMine)),
      // ปุ่มภาษาใช้ richmenuswitch: แอป LINE สลับเมนูเองทันที แล้วส่ง postback lang=xx มาให้ระบบจำภาษา
      ...LANGS.map((l, i) => box([0, 833, 1667][i], 1400, [833, 834, 833][i], 286, { type: "richmenuswitch", richMenuAliasId: alias(l), data: `lang=${l}` })),
    ],
  };
}

const cmd = process.argv[2];
if (cmd === "status") {
  for (const lang of LANGS) console.log(lang, getSetting("richmenu_" + lang) ? "มี id ในระบบ" : "-");
  console.log("live:", getSetting("richmenu_live") === "1" ? "ใช่" : "ไม่");
  const def = (await call("GET", `${API}/user/all/richmenu`).catch(() => ({}))).richMenuId;
  console.log("ค่าเริ่มต้นของ OA:", def ? (def === getSetting("richmenu_th") ? "เมนูไทยของระบบ (ตรงกัน)" : "เมนูอื่นที่ไม่ตรงกับระบบ") : "(ไม่มีจาก API)");
  console.log("rich menu ที่สร้างผ่าน API:", (await call("GET", `${API}/richmenu/list`)).richmenus?.map((m) => m.name).join(", ") || "(ไม่มี)");
  const n = {};
  for (const p of prefs()) n[p.lang] = (n[p.lang] ?? 0) + 1;
  console.log("ผู้ใช้ที่ระบบรู้ภาษา:", Object.entries(n).map(([l, c]) => `${l}=${c}`).join(" ") || "(ไม่มี)");
} else if (cmd === "upload") {
  for (const lang of LANGS) {
    const old = getSetting("richmenu_" + lang);
    const { richMenuId } = await call("POST", `${API}/richmenu`, menuDef(lang));
    await call("POST", `https://api-data.line.me/v2/bot/richmenu/${richMenuId}/content`, readFileSync(join(root, "richmenu", `richmenu-${lang}.png`)), "image/png");
    setSetting("richmenu_" + lang, richMenuId);
    // alias ชี้เมนูชุดใหม่ (มีอยู่แล้ว → อัปเดต, ยังไม่มี → สร้าง)
    await call("POST", `${API}/richmenu/alias/${alias(lang)}`, { richMenuId }).catch(() => call("POST", `${API}/richmenu/alias`, { richMenuAliasId: alias(lang), richMenuId }));
    if (old) await call("DELETE", `${API}/richmenu/${old}`).catch(() => {});
    console.log(`${lang}: สร้างแล้ว → ${liffUrl("?p=start&lang=" + lang)}`);
  }
  if (getSetting("richmenu_live") === "1") {
    await call("POST", `${API}/user/all/richmenu/${getSetting("richmenu_th")}`);
    console.log("ตั้งเมนูไทยชุดใหม่เป็นค่าเริ่มต้นแล้ว (live อยู่)");
  }
} else if (cmd === "link") {
  const all = prefs();
  const users = process.argv[3] ? [{ line_user_id: process.argv[3], lang: all.find((p) => p.line_user_id === process.argv[3])?.lang ?? "th" }] : all;
  for (const u of users) {
    const ok = await call("POST", `${API}/user/${encodeURIComponent(u.line_user_id)}/richmenu/${getSetting("richmenu_" + u.lang)}`).then(() => true, () => false);
    console.log(u.line_user_id.slice(0, 8) + "…", u.lang, ok ? "ผูกแล้ว" : "ไม่สำเร็จ");
  }
  if (!users.length) console.log("ยังไม่มีผู้ใช้ — ให้คนนั้นส่งข้อความหาบอท 1 ครั้งก่อน");
} else if (cmd === "live") {
  const th = getSetting("richmenu_th");
  if (!th) { console.error("รัน upload ก่อน"); process.exit(1); }
  await call("POST", `${API}/user/all/richmenu/${th}`);
  setSetting("richmenu_live", "1");
  console.log("เปิดใช้จริงแล้ว: เมนูไทยเป็นค่าเริ่มต้นของ OA");
} else if (cmd === "off") {
  await call("DELETE", `${API}/user/all/richmenu`).catch((e) => console.log(String(e.message)));
  const ids = prefs().map((r) => r.line_user_id);
  for (let i = 0; i < ids.length; i += 500) await call("POST", `${API}/richmenu/bulk/unlink`, { userIds: ids.slice(i, i + 500) });
  setSetting("richmenu_live", "0");
  console.log(`ปิดแล้ว (ถอดเมนูรายคน ${ids.length} คน)`);
} else {
  console.log("คำสั่ง: status | upload | link [userId] | live | off");
}
