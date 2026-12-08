"use client";
import { ReviewBadge, useReviewCounts } from "@/components/ReviewCounts";

import { ApprovalPanel } from "@/components/ApprovalPanel";
import { Top, useStaff } from "@/components/ui";

export default function SupervisorPage() {
  const me = useStaff("supervisor");
  const counts = useReviewCounts(me);
  return <>
    <Top title={<>งานรออนุมัติ<ReviewBadge count={counts.total} /></>} me={me}>

      {me?.role === "hr" && <><a className="toplink" href="/dashboard">Dashboard ผู้บริหาร</a><a className="toplink" href="/dashboard/report">สรุป OT แบบละเอียด</a></>}
    </Top>
    <main>
      {me && <ApprovalPanel counts={counts} me={me} />}
    </main>
  </>;
}