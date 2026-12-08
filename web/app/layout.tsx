import type { Metadata, Viewport } from "next";
import { Sarabun } from "next/font/google";
import { Toaster } from "@/components/ui";
import "./globals.css";

// Sarabun ครอบคลุมไทย/ละติน · ลาวและเมียนมาใช้ฟอนต์ของเครื่อง (ดูลำดับใน globals.css)
const sarabun = Sarabun({ variable: "--font-sarabun", subsets: ["thai", "latin"], weight: ["400", "700", "800"], display: "swap" });

export const metadata: Metadata = {
  title: "ระบบ OT งานดูแลสถานที่",
  description: "ระบบบันทึกและตรวจรับรอง OT พนักงาน",
};
export const viewport: Viewport = { width: "device-width", initialScale: 1, viewportFit: "cover" };

export default function RootLayout({ children }: LayoutProps<"/">) {
  return (
    <html lang="th" className={sarabun.variable}>
      <body>
        {children}
        <Toaster />
      </body>
    </html>
  );
}
