"use client";
import { useEffect, useState } from "react";
import { api, type Me } from "@/lib/client";

const changed = "review-counts-changed";
export function refreshReviewCounts() { window.dispatchEvent(new Event(changed)); }

export type ReviewCounts = { line: number; pending: number; pending_hr: number; working: number; total: number };

export function useReviewCounts(me: Me | null | undefined) {
  const [counts, setCounts] = useState<ReviewCounts>({ line: 0, pending: 0, pending_hr: 0, working: 0, total: 0 });
  const id = me?.id;
  const role = me?.role;
  useEffect(() => {
    if (!id || !role || !["admin", "hr", "supervisor"].includes(role)) return;
    let sequence = 0;
    async function refresh() {
      if (document.hidden) return;
      const request = ++sequence;
      try {
        const latest = await api<ReviewCounts>("GET", "/api/review/counts");
        if (request === sequence) setCounts(latest);
      } catch { /* Retry on the next refresh. */ }
    }
    void refresh();
    const timer = window.setInterval(refresh, 30000);
    document.addEventListener("visibilitychange", refresh);
    window.addEventListener(changed, refresh);
    return () => {
      ++sequence;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", refresh);
      window.removeEventListener(changed, refresh);
    };
  }, [id, role]);
  return counts;
}

export function ReviewBadge({ count }: { count: number }) {
  return count > 0 ? <span className="review-count" aria-label={`รอตรวจ ${count} รายการ`}>{count}</span> : null;
}
