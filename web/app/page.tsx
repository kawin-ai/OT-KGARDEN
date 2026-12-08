import { LoginForm } from "@/components/LoginForm";

export const dynamic = "force-dynamic";

export default function Home() {
  return (
    <>
      <main className="login-page">
        <LoginForm />
        <div className="login-copyright">ระบบบริหาร OT · KG Facility</div>
      </main>
    </>
  );
}
