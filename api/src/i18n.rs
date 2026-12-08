//! ข้อความที่บอท LINE ส่ง 3 ภาษา: ไทย (th) · ລາວ (lo) · မြန်မာ (my) — คัดลอกจาก server/i18n.js ของระบบเดิม
//! คำแปลลาว/เมียนมาเป็นฉบับร่าง — ให้ผู้ใช้ภาษานั้นตรวจก่อนใช้จริง
use crate::otcalc::local_date;

pub const LANGS: [&str; 3] = ["th", "lo", "my"];

/// แปลงรหัสภาษาจาก LINE/เบราว์เซอร์ (เช่น "lo-LA", "my") เป็น th|lo|my — ไม่รู้จักคืน None
pub fn norm_lang(l: &str) -> Option<&'static str> {
    let s = l.trim().to_lowercase();
    ["lo", "my", "th"].into_iter().find(|p| s.starts_with(p))
}

fn msg(lang: &str, key: &str) -> Option<&'static str> {
    Some(match (lang, key) {
        ("th", "linkVerified") => "✅ ยืนยันการผูกบัญชี LINE แล้ว คุณเข้าใช้งานระบบ OT ผ่านเมนูในแชทนี้ได้เลย",
        ("lo", "linkVerified") => "✅ ຢືນຢັນການເຊື່ອມບັນຊີ LINE ແລ້ວ. ທ່ານສາມາດເຂົ້າໃຊ້ລະບົບ OT ຜ່ານເມນູໃນແຊັດນີ້ໄດ້ແລ້ວ.",
        ("my", "linkVerified") => "✅ သင့် LINE အကောင့် ချိတ်ဆက်မှုကို အတည်ပြုပြီးပါပြီ။ ယခု ဤချတ်ရှိ မီနူးမှတစ်ဆင့် OT စနစ်ကို အသုံးပြုနိုင်ပါပြီ။",
        ("th", "noCurrent") => "ไม่มีงานที่กำลังทำอยู่ รูปนี้ยังไม่ถูกบันทึก กรุณากด \"เริ่มงาน OT\" ก่อน",
        ("th", "photoSaved") => "บันทึกรูประหว่างทำงานเข้ารายการ {no} แล้ว",
        ("th", "photoFailed") => "บันทึกรูปไม่สำเร็จ: {err}\nกรุณาส่งรูปผ่านเมนู \"ส่งรูป / ความคืบหน้า\" แทน",
        ("th", "mySummary") => "OT ของคุณ\nอนุมัติแล้ว {a} ชม.\nรอตรวจ {p} ชม.",
        ("th", "groupJoin") => "สวัสดีครับ บอทระบบ OT งานดูแลสถานที่เข้ากลุ่มแล้ว\n• กดปุ่มด้านล่างเพื่อเริ่ม/จบงาน OT — แต่ละคนจะเข้าด้วยบัญชี LINE ของตัวเอง\n• พิมพ์ \"เมนู\" เมื่อต้องการเรียกปุ่มอีกครั้ง\n• รูปที่ส่งในกลุ่มจะไม่ถูกบันทึกเป็นหลักฐาน OT",
        ("th", "groupPrivate") => "ชั่วโมง OT เป็นข้อมูลส่วนตัว จึงไม่แสดงในกลุ่ม\nกดเมนู \"รายการ OT ของฉัน\" หรือพิมพ์ \"สรุป\" ในแชทส่วนตัวกับบอท",
        ("th", "menuAlt") => "เมนู OT",
        ("th", "menuTitle") => "OT งานดูแลสถานที่",
        ("th", "menuText") => "เลือกเมนู",
        ("th", "btnStart") => "เริ่มงาน OT",
        ("th", "btnProgress") => "ส่งรูป / ความคืบหน้า",
        ("th", "btnFinish") => "จบงาน OT",
        ("th", "btnMine") => "รายการ OT ของฉัน",
        ("th", "chatBar") => "เมนู OT",
        ("th", "summary") => "✅ ส่งตรวจแล้ว เลขที่ {no}\nงาน: JOB {seq} {job}\nโรงงาน: {factory}\nเวลา: {start}–{end} พัก {brk} นาที\nชั่วโมงที่รายงาน: {h} ชม.\nสถานะ: รอหัวหน้าตรวจ",
        ("lo", "noCurrent") => "ບໍ່ມີວຽກທີ່ກຳລັງເຮັດຢູ່ ຮູບນີ້ຍັງບໍ່ຖືກບັນທຶກ ກະລຸນາກົດ \"ເລີ່ມວຽກ OT\" ກ່ອນ",
        ("lo", "photoSaved") => "ບັນທຶກຮູບລະຫວ່າງເຮັດວຽກເຂົ້າລາຍການ {no} ແລ້ວ",
        ("lo", "photoFailed") => "ບັນທຶກຮູບບໍ່ສຳເລັດ: {err}\nກະລຸນາສົ່ງຮູບຜ່ານເມນູ \"ສົ່ງຮູບ / ຄວາມຄືບໜ້າ\" ແທນ",
        ("lo", "mySummary") => "OT ຂອງທ່ານ\nອະນຸມັດແລ້ວ {a} ຊມ.\nລໍຖ້າກວດ {p} ຊມ.",
        ("lo", "groupJoin") => "ສະບາຍດີ ບອທລະບົບ OT ເຂົ້າກຸ່ມແລ້ວ\n• ກົດປຸ່ມເພື່ອເລີ່ມ/ຈົບວຽກ OT — ແຕ່ລະຄົນເຂົ້າດ້ວຍບັນຊີ LINE ຂອງຕົນເອງ\n• ພິມ \"ເມນູ\" ເພື່ອເອີ້ນປຸ່ມອີກຄັ້ງ\n• ຮູບທີ່ສົ່ງໃນກຸ່ມຈະບໍ່ຖືກບັນທຶກເປັນຫຼັກຖານ OT",
        ("lo", "groupPrivate") => "ຊົ່ວໂມງ OT ເປັນຂໍ້ມູນສ່ວນຕົວ ຈຶ່ງບໍ່ສະແດງໃນກຸ່ມ\nກົດເມນູ \"ລາຍການ OT ຂອງຂ້ອຍ\" ຫຼື ພິມ \"ສະຫຼຸບ\" ໃນແຊັດສ່ວນຕົວກັບບອທ",
        ("lo", "menuAlt") => "ເມນູ OT",
        ("lo", "menuTitle") => "OT ງານດູແລສະຖານທີ່",
        ("lo", "menuText") => "ເລືອກເມນູ",
        ("lo", "btnStart") => "ເລີ່ມວຽກ OT",
        ("lo", "btnProgress") => "ສົ່ງຮູບ / ຄວາມຄືບໜ້າ",
        ("lo", "btnFinish") => "ຈົບວຽກ OT",
        ("lo", "btnMine") => "ລາຍການ OT ຂອງຂ້ອຍ",
        ("lo", "chatBar") => "ເມນູ OT",
        ("lo", "summary") => "✅ ສົ່ງກວດແລ້ວ ເລກທີ {no}\nວຽກ: JOB {seq} {job}\nໂຮງງານ: {factory}\nເວລາ: {start}–{end} ພັກ {brk} ນາທີ\nຊົ່ວໂມງທີ່ລາຍງານ: {h} ຊມ.\nສະຖານະ: ລໍຖ້າຫົວໜ້າກວດ",
        ("my", "noCurrent") => "လုပ်နေဆဲ အလုပ် မရှိပါ။ ဤဓာတ်ပုံကို မသိမ်းရသေးပါ။ \"OT စတင်ရန်\" ကို အရင်နှိပ်ပါ",
        ("my", "photoSaved") => "အလုပ်လုပ်နေစဉ် ဓာတ်ပုံကို {no} တွင် သိမ်းပြီးပါပြီ",
        ("my", "photoFailed") => "ဓာတ်ပုံ သိမ်း၍ မရပါ: {err}\n\"ဓာတ်ပုံ / တိုးတက်မှု\" မီနူးမှ ပို့ပါ",
        ("my", "mySummary") => "သင့် OT\nအတည်ပြုပြီး {a} နာရီ\nစစ်ဆေးရန် စောင့်ဆဲ {p} နာရီ",
        ("my", "groupJoin") => "မင်္ဂလာပါ။ OT စနစ် ဘော့ အုပ်စုထဲ ဝင်ပြီးပါပြီ\n• OT စတင်/ပြီးဆုံးရန် ခလုတ်ကို နှိပ်ပါ — လူတိုင်း မိမိ LINE အကောင့်ဖြင့် ဝင်ပါမည်\n• ခလုတ်ကို ပြန်ခေါ်ရန် \"မီနူး\" ဟု ရိုက်ပါ\n• အုပ်စုတွင် ပို့သော ဓာတ်ပုံများကို OT အထောက်အထားအဖြစ် မသိမ်းပါ",
        ("my", "groupPrivate") => "OT နာရီသည် ကိုယ်ရေးအချက်အလက် ဖြစ်၍ အုပ်စုတွင် မပြပါ\n\"ကျွန်ုပ်၏ OT စာရင်း\" မီနူးကို နှိပ်ပါ သို့မဟုတ် ဘော့နှင့် ကိုယ်ပိုင်ချက်တွင် \"အကျဉ်း\" ဟု ရိုက်ပါ",
        ("my", "menuAlt") => "OT မီနူး",
        ("my", "menuTitle") => "OT စနစ်",
        ("my", "menuText") => "မီနူး ရွေးပါ",
        ("my", "btnStart") => "OT စတင်ရန်",
        ("my", "btnProgress") => "ဓာတ်ပုံ / တိုးတက်မှု",
        ("my", "btnFinish") => "OT ပြီးဆုံးရန်",
        ("my", "btnMine") => "ကျွန်ုပ်၏ OT စာရင်း",
        ("my", "chatBar") => "OT မီနူး",
        ("my", "summary") => "✅ စစ်ဆေးရန် ပို့ပြီး နံပါတ် {no}\nအလုပ်: JOB {seq} {job}\nစက်ရုံ: {factory}\nအချိန်: {start}–{end} နားချိန် {brk} မိနစ်\nတင်ပြသော နာရီ: {h} နာရီ\nအခြေအနေ: ခေါင်းဆောင် စစ်ဆေးရန် စောင့်ဆဲ",
        _ => return None,
    })
}

/// ข้อความตามภาษา แทน {ตัวแปร} — ภาษาไม่รู้จักใช้ไทย
pub fn tr(lang: &str, key: &str, vars: &[(&str, &str)]) -> String {
    let mut s = msg(lang, key).or_else(|| msg("th", key)).unwrap_or(key).to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// เวลา HH.MM ตามเวลาไทย (ไทยต่อท้าย "น.")
pub fn fmt_time(lang: &str, ms: Option<i64>) -> String {
    let Some(ms) = ms else { return "-".into() };
    let min = (ms + 7 * 3_600_000).div_euclid(60_000).rem_euclid(1_440);
    let t = format!("{:02}.{:02}", min / 60, min % 60);
    if lang == "lo" || lang == "my" { t } else { format!("{t} น.") }
}

/// ปี พ.ศ. ของเวลา (ตามเวลาไทย) — ใช้ในเลขที่รายการ OT-2569-00001
pub fn buddhist_year(ms: i64) -> i64 {
    local_date(ms)[..4].parse::<i64>().unwrap_or(1970) + 543
}

/// คำที่ใช้เรียกเมนูในกลุ่ม (ทุกภาษา)
pub fn is_menu_word(text: &str) -> bool {
    let t: String = text.trim().to_lowercase().split_whitespace().collect();
    ["เมนู", "menu", "ot", "โอที", "เมนูot", "ເມນູ", "ເມນູot", "မီနူး", "မီနူးot", "otမီနူး"].contains(&t.as_str())
}

/// คำถามเรื่องชั่วโมง/สรุป (ทุกภาษา)
pub fn is_summary_word(text: &str) -> bool {
    ["สรุป", "ชั่วโมง", "ของฉัน", "ສະຫຼຸບ", "ຊົ່ວໂມງ", "ຂອງຂ້ອຍ", "အကျဉ်း", "နာရီ", "ကျွန်ုပ်၏"].iter().any(|w| text.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_message_and_line_limits_hold() {
        for l in LANGS {
            for k in ["noCurrent","photoSaved","photoFailed","mySummary","groupJoin","groupPrivate","menuAlt","menuTitle","menuText","btnStart","btnProgress","btnFinish","btnMine","chatBar","summary"] {
                assert!(msg(l, k).is_some_and(|s| !s.is_empty()), "{l}.{k} ว่าง");
            }
            for k in ["btnStart", "btnProgress", "btnFinish", "btnMine"] {
                assert!(tr(l, k, &[]).chars().map(char::len_utf16).sum::<usize>() <= 20, "{l} ป้าย {k} เกิน 20");
            }
            assert!(tr(l, "menuTitle", &[]).encode_utf16().count() <= 40 && tr(l, "menuText", &[]).encode_utf16().count() <= 60);
            assert!(tr(l, "chatBar", &[]).encode_utf16().count() <= 14, "{l} chatBar เกิน 14");
        }
        assert_eq!(norm_lang("lo-LA"), Some("lo"));
        assert_eq!(norm_lang("my"), Some("my"));
        assert_eq!(norm_lang("en"), None);
        let t = crate::otcalc::bkk_to_ms("2026-12-07", "17:00").unwrap();
        assert_eq!(fmt_time("th", Some(t)), "17.00 น.");
        assert_eq!(fmt_time("my", Some(t)), "17.00");
        assert_eq!(buddhist_year(t), 2569);
        for w in ["เมนู", "ເມນູ", "မီနူး", "OT", "เมนู ot"] {
            assert!(is_menu_word(w), "{w}");
        }
        assert!(!is_menu_word("ขอเมนูหน่อย"));
        assert!(is_summary_word("အကျဉ်း") && !is_summary_word("hello"));
        assert_eq!(tr("lo", "photoSaved", &[("no", "OT-1")]).contains("OT-1"), true);
    }
}
