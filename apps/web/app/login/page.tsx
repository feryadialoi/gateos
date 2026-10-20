import type { Metadata } from "next";
import { LoginForm } from "./login-form";

export const metadata: Metadata = {
  title: "Sign in",
};

export default function LoginPage() {
  return (
    <div className="flex min-h-dvh flex-col items-center justify-center px-4 py-10">
      <LoginForm />
      <footer className="mt-10 text-xs text-subtle">
        Stein-Gate · v0.1.0
      </footer>
    </div>
  );
}
