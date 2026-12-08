// ตัวเรียก API ฝั่งเซิร์ฟเวอร์ของ Next.js → API (Rust)
const API_URL = process.env.OT_API_URL ?? "http://127.0.0.1:8096";

export type Health = {
  ok: boolean;
  dev?: boolean;
  db: string;
  tables?: number;
  line?: { webhookSecret: boolean; messagingToken: boolean; liffId: boolean; loginChannelId: boolean };
};

export async function getHealth(): Promise<Health | null> {
  try {
    const res = await fetch(`${API_URL}/api/health`, { cache: "no-store" });
    return (await res.json()) as Health;
  } catch {
    return null;
  }
}
