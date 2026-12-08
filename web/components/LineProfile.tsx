"use client";
import { useState } from "react";

export function LineProfile({ name, picture }: { name: string | null; picture: string | null }) {
  const [failed, setFailed] = useState<string | null>(null);
  return <span className="line-review-profile">
    {picture && picture !== failed
      ? <img alt="" src={picture} loading="lazy" referrerPolicy="no-referrer" onError={() => setFailed(picture)} />
      : <span aria-hidden="true">{name?.trim().slice(0, 1) || "·"}</span>}
    {name || "ไม่ระบุชื่อ"}
  </span>;
}