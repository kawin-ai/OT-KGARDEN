# OT-KGARDEN

ระบบบันทึกและอนุมัติ OT ชุดใหม่: API เขียนด้วย Rust, ฐานข้อมูล PostgreSQL, หน้าเว็บ Next.js และเชื่อมกับ LINE OA

## โครงสร้าง

| โฟลเดอร์ | หน้าที่ |
| --- | --- |
| `api/` | API (Rust + axum + sqlx) รันใน Docker พอร์ต 8096 สร้างตารางเองตอนเริ่ม (`api/migrations`) |
| `web/` | หน้าเว็บ Next.js ส่งต่อ `/api/*` ไปที่ API |
| `scripts/` | สคริปต์ย้ายข้อมูลจากระบบเก่า และจัดการ rich menu ของ LINE |
| `richmenu/` | ภาพและข้อความของ rich menu 3 ภาษา |
| `docker-compose.yml` | ฐานข้อมูล + API |

## สิ่งที่ต้องมีในเครื่อง

- Docker Desktop (มี `docker compose`)
- Node.js 22 ขึ้นไป
- Git

ไม่ต้องลง Rust เพราะ API ถูก build ใน Docker

## ลงเครื่องใหม่

1. ดึงโค้ด

   ```
   git clone https://github.com/kawin-ai/OT-KGARDEN.git
   cd OT-KGARDEN
   ```

2. สร้างไฟล์ `.env` จากตัวอย่าง แล้วใส่ค่า

   ```
   copy .env.example .env
   ```

   - `POSTGRES_PASSWORD` ต้องใส่ (ตั้งเองได้ ถ้าไม่ใส่ `docker compose` จะไม่ยอมเริ่ม)
   - `OT_DEV=1` เปิดโหมดทดลอง เลือกผู้ใช้สาธิตเข้าระบบได้จากเครื่องตัวเอง ใช้งานจริงให้ตั้งเป็น `0`
   - ค่า `LINE_*`, `LIFF_ID`, `OT_BASE_URL` เว้นว่างได้ถ้ายังไม่ต่อ LINE

   ไฟล์ `.env` ไม่ได้อยู่ใน repo ถ้าจะใช้ค่า LINE ชุดเดิม ให้คัดลอกไฟล์ `.env` จากเครื่องเดิมมาเองทางช่องทางที่ปลอดภัย

3. เปิดฐานข้อมูลและ API (ครั้งแรกจะ build นานหลายนาที)

   ```
   docker compose up -d --build
   ```

   ตรวจว่าขึ้นแล้ว: เปิด http://127.0.0.1:8096/api/health

4. (ไม่บังคับ) ใส่ข้อมูลสาธิต ใช้กับฐานข้อมูลว่างเท่านั้น

   PowerShell:

   ```
   Get-Content -Raw -Encoding UTF8 api\fixtures\dev-seed.sql | docker compose exec -T db psql -U kgot -d kgot
   ```

   macOS / Linux:

   ```
   docker compose exec -T db psql -U kgot -d kgot < api/fixtures/dev-seed.sql
   ```

5. เปิดหน้าเว็บ

   ```
   cd web
   npm install
   npm run dev -- -p 3100
   ```

   แล้วเปิด http://localhost:3100

   ถ้า API อยู่เครื่องอื่นหรือพอร์ตอื่น ตั้ง `OT_API_URL` ก่อนรัน (ค่าเริ่มต้น `http://127.0.0.1:8096`)

## ข้อมูลไม่ได้มากับ Git

ข้อมูลในฐานข้อมูลและรูปหลักฐานอยู่ใน Docker volume (`pgdata`, `otdata`) ของแต่ละเครื่อง เครื่องใหม่จะเริ่มจากฐานข้อมูลว่าง

ย้ายข้อมูลจากระบบเก่า (SQLite) เข้าระบบนี้:

```
node scripts/migrate-from-sqlite.mjs            # ดูยอดที่จะย้าย ไม่เขียนอะไร
node scripts/migrate-from-sqlite.mjs --apply    # ย้ายจริง (ล้างข้อมูลในระบบใหม่แล้วใส่ใหม่ทั้งชุด)
```

สคริปต์มองหาข้อมูลระบบเก่าที่ `../ot/data` เปลี่ยนที่ได้ด้วยตัวแปร `OT_OLD_DATA`

## Rich menu ของ LINE

```
node --env-file=.env scripts/richmenu.mjs status
```

คำสั่งอื่น (`upload`, `link`, `live`, `off`) ดูคำอธิบายที่หัวไฟล์ `scripts/richmenu.mjs`

## คำสั่งที่ใช้บ่อย

```
docker compose logs -f api     # ดู log ของ API
docker compose down            # ปิด (ข้อมูลยังอยู่)
docker compose up -d --build   # เปิดใหม่หลังแก้โค้ด API
```
