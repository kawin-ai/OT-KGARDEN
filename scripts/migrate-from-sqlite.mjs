// ย้ายข้อมูลจากระบบเก่า (SQLite) มาระบบใหม่ (Postgres ใน docker compose) — รันซ้ำได้ ทุกครั้งล้างของเดิมในระบบใหม่แล้วใส่ใหม่ทั้งชุด
//   node scripts/migrate-from-sqlite.mjs            ดูยอดที่จะย้าย (ไม่เขียนอะไร)
//   node scripts/migrate-from-sqlite.mjs --apply    ย้ายจริง: ข้อมูล + ไฟล์รูป แล้วตรวจยอดเทียบ
// ระบบเก่าถูกเปิดแบบอ่านอย่างเดียว ไม่มีการแก้ไข · ไม่ย้าย sessions (ทุกคนเข้าใหม่ผ่าน LINE เอง)
import { DatabaseSync } from "node:sqlite";
import { execFileSync } from "node:child_process";
import { existsSync, writeFileSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const oldData = process.env.OT_OLD_DATA ?? join(root, "..", "ot", "data");
const apply = process.argv.includes("--apply");

// ลำดับตามการอ้างอิง (พ่อก่อนลูก)
const TABLES = ["factories", "areas", "projects", "jobs", "employees", "supervisor_factories", "line_accounts", "ot_entries", "breaks", "photos", "progress_notes", "approvals", "audit_log", "line_events", "line_outbox", "line_groups", "line_prefs", "settings", "import_batches"];
const BOOL = new Set(["active", "is_template", "is_demo", "needs_review", "locked", "sent"]);
const WITH_ID = ["factories", "areas", "projects", "jobs", "employees", "line_accounts", "ot_entries", "breaks", "photos", "progress_notes", "approvals", "audit_log", "line_outbox", "line_groups", "import_batches"];

const db = new DatabaseSync(join(oldData, "ot.sqlite"), { readOnly: true });
const lit = (col, v) => {
  if (v === null || v === undefined) return "NULL";
  if (BOOL.has(col)) return v ? "TRUE" : "FALSE";
  if (typeof v === "number" || typeof v === "bigint") return String(v);
  return "'" + String(v).replace(/'/g, "''") + "'";
};

const counts = {};
let sql = "BEGIN;\nTRUNCATE " + [...TABLES, "sessions"].join(", ") + " RESTART IDENTITY CASCADE;\n";
for (const t of TABLES) {
  const rows = db.prepare(`SELECT * FROM ${t}`).all();
  counts[t] = rows.length;
  for (const r of rows) {
    if (t === "photos") r.file_path = String(r.file_path).replaceAll("\\", "/"); // ระบบเก่ารันบน Windows
    const cols = Object.keys(r);
    sql += `INSERT INTO ${t}(${cols.join(", ")}) VALUES (${cols.map((c) => lit(c, r[c])).join(", ")});\n`;
  }
}
// ใส่ id เองแล้วต้องเลื่อนตัวนับ ไม่งั้นแถวใหม่จะชน id เดิม
for (const t of WITH_ID) sql += `SELECT setval(pg_get_serial_sequence('${t}', 'id'), COALESCE((SELECT MAX(id) FROM ${t}), 0) + 1, false);\n`;
sql += "COMMIT;\n";

console.table(counts);
if (!apply) {
  console.log("ยังไม่ได้เขียนอะไร — เพิ่ม --apply เพื่อย้ายจริง");
  process.exit(0);
}

const compose = (args, opts = {}) => execFileSync("docker", ["compose", ...args], { cwd: root, encoding: "utf8", maxBuffer: 64 << 20, ...opts });
const psql = (input) => compose(["exec", "-T", "db", "sh", "-c", 'psql -v ON_ERROR_STOP=1 -qAt -U "$POSTGRES_USER" -d "$POSTGRES_DB"'], { input });

psql(sql);

// ไฟล์รูป: ล้างของเดิมในระบบใหม่แล้วคัดลอกทั้งโฟลเดอร์
compose(["exec", "-T", "-u", "root", "api", "sh", "-c", "rm -rf /data/photos"]);
if (existsSync(join(oldData, "photos"))) {
  compose(["cp", join(oldData, "photos"), "api:/data/photos"]);
  compose(["exec", "-T", "-u", "root", "api", "sh", "-c", "chown -R app /data/photos"]);
}

// ตรวจยอด: จำนวนแถวทุกตาราง + ผลรวมนาที + ไฟล์รูปครบทุกแถว
let bad = 0;
const got = Object.fromEntries(psql(TABLES.map((t) => `SELECT '${t}', COUNT(*) FROM ${t};`).join("\n")).trim().split("\n").map((l) => l.split("|")));
for (const t of TABLES) if (Number(got[t]) !== counts[t]) { bad++; console.error(`✗ ${t}: เก่า ${counts[t]} ใหม่ ${got[t]}`); }
const sumOld = db.prepare("SELECT COALESCE(SUM(reported_minutes),0) r, COALESCE(SUM(approved_minutes),0) a FROM ot_entries").get();
const sumNew = psql("SELECT COALESCE(SUM(reported_minutes),0), COALESCE(SUM(approved_minutes),0) FROM ot_entries;").trim().split("|").map(Number);
if (sumNew[0] !== Number(sumOld.r) || sumNew[1] !== Number(sumOld.a)) { bad++; console.error(`✗ ผลรวมนาทีไม่ตรง: เก่า ${sumOld.r}/${sumOld.a} ใหม่ ${sumNew.join("/")}`); }
const dir = mkdtempSync(join(tmpdir(), "kgot-"));
const list = join(dir, "photos.txt");
writeFileSync(list, psql("SELECT file_path FROM photos;"));
compose(["cp", list, "api:/tmp/photos.txt"]);
rmSync(dir, { recursive: true });
const missing = compose(["exec", "-T", "api", "sh", "-c", 'n=0; while IFS= read -r f; do [ -z "$f" ] || [ -f "/data/$f" ] || { echo "$f"; n=$((n+1)); }; done < /tmp/photos.txt; echo "missing=$n"']).trim();
if (!missing.endsWith("missing=0")) { bad++; console.error("✗ ไฟล์รูปไม่ครบ:\n" + missing); }

console.log(bad ? `พบปัญหา ${bad} จุด` : `ย้ายครบ: ${TABLES.length} ตาราง · นาทีรายงาน ${sumNew[0]} · นาทีอนุมัติ ${sumNew[1]} · รูป ${counts.photos} ไฟล์`);
process.exit(bad ? 1 : 0);
