export type ClaimedEmployee = {
  claimed_emp_code: string | null;
  claimed_title: string | null;
  claimed_first_th: string | null;
  claimed_last_th: string | null;
  claimed_first_en: string | null;
  claimed_last_en: string | null;
  claimed_nickname: string | null;
  claimed_department: string | null;
  claimed_position: string | null;
};

export function EmployeeReview({ employee: e }: { employee: ClaimedEmployee }) {
  const name = (parts: (string | null)[]) => parts.filter(p => p?.trim() && p.trim() !== "-").join(" ");
  const fields = [
    ["รหัสพนักงาน", e.claimed_emp_code], ["คำนำหน้า", e.claimed_title],
    ["ชื่อ–นามสกุลภาษาไทย", name([e.claimed_first_th, e.claimed_last_th])], ["ชื่อ–นามสกุลภาษาอังกฤษ", name([e.claimed_first_en, e.claimed_last_en])],
    ["แผนก", e.claimed_department], ["ตำแหน่ง", e.claimed_position],
  ];
  return <dl className="employee-review">{fields.map(([label, value]) => (
    <div key={label}><dt>{label}</dt><dd>{value || "ไม่ระบุ"}</dd></div>
  ))}</dl>;
}
