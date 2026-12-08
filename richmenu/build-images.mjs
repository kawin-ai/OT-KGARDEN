// สร้างภาพ rich menu 3 ภาษา (richmenu-th.png / -lo.png / -my.png ขนาด 2500×1686) จาก richmenu.html
// ใช้ Microsoft Edge แบบ headless จับภาพ — รันเฉพาะเมื่อแก้ดีไซน์/ข้อความ:  node richmenu/build-images.mjs
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const dir = dirname(fileURLToPath(import.meta.url));
const edge = [process.env.EDGE_PATH, 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', 'C:/Program Files/Microsoft/Edge/Application/msedge.exe'].find(p => p && existsSync(p));
if (!edge) { console.error('ไม่พบ Microsoft Edge — ตั้ง EDGE_PATH ให้ชี้ msedge.exe หรือ chrome.exe'); process.exit(1); }
const W = 2500, H = 1686;
for (const lang of ['th', 'lo', 'my']) {
  const out = join(dir, `richmenu-${lang}.png`);
  const url = pathToFileURL(join(dir, 'richmenu.html')).href + '?lang=' + lang;
  execFileSync(edge, ['--headless=new', '--disable-gpu', '--hide-scrollbars', '--force-device-scale-factor=1', `--window-size=${W},${H}`, '--virtual-time-budget=3000', `--screenshot=${out}`, url], { stdio: 'ignore' });
  const b = readFileSync(out); const w = b.readUInt32BE(16), h = b.readUInt32BE(20);
  const kb = Math.round(statSync(out).size / 1024);
  console.log(`${lang}: ${w}×${h} ${kb} KB${w !== W || h !== H ? '  ⚠ ขนาดไม่ตรง 2500×1686' : ''}${kb > 1000 ? '  ⚠ เกิน 1 MB (LINE ไม่รับ)' : ''}`);
}
