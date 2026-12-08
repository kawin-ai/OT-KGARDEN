import type { NextConfig } from "next";

// API (Rust) อยู่คนละโปรเซส — ส่งต่อ /api/* ไปให้ เพื่อให้หน้าเว็บเรียกแบบ same-origin ได้
const API_URL = process.env.OT_API_URL ?? "http://127.0.0.1:8096";

const nextConfig: NextConfig = {
  async rewrites() {
    return [{ source: "/api/:path*", destination: `${API_URL}/api/:path*` }];
  },
};

export default nextConfig;
