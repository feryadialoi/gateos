"use client";

import { useState } from "react";
import { useRouter } from "next/navigation";
import {
  CircleUser,
  Laptop,
  LogOut,
  Moon,
  ShieldCheck,
  Sun,
} from "lucide-react";
import { toast } from "sonner";
import { errorMessage, formatDateTime } from "@/lib/format";
import { useMe } from "@/lib/queries";
import { api } from "@/lib/api/client";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";

export function SettingsPage() {
  const me = useMe();
  return (
    <div className="space-y-6">
      <AccountCard me={me} />
      <SessionsCard userEmail={me.data?.email} />
      <ThemeCard />
      <DangerCard userEmail={me.data?.email} />
    </div>
  );
}

type User = NonNullable<ReturnType<typeof useMe>["data"]>;

function AccountCard({ me }: { me: { data?: User; isPending: boolean; error: Error | null } }) {
  if (me.isPending) {
    return (
      <Card className="px-5 py-5" aria-busy>
        <div className="flex items-center gap-3">
          <Skeleton className="size-12 rounded-full" />
          <div className="space-y-2">
            <Skeleton className="h-4 w-40" />
            <Skeleton className="h-3 w-56" />
          </div>
        </div>
      </Card>
    );
  }

  const user = me.data;
  return (
    <Card>
      <CardHeader>
        <CardTitle>Account</CardTitle>
        <CardDescription>Your profile, straight from the gateway.</CardDescription>
      </CardHeader>
      <CardContent className="pb-5">
        <div className="flex items-center gap-4">
          <div
            className="flex size-12 shrink-0 items-center justify-center rounded-full border border-line bg-raised text-sm font-semibold text-muted"
            aria-hidden
          >
            {(user?.display_name ?? "?")
              .split(/\s+/)
              .map((p) => p[0])
              .filter(Boolean)
              .slice(0, 2)
              .join("")
              .toUpperCase() || <CircleUser className="size-5" />}
          </div>
          <dl className="grid gap-x-8 gap-y-1.5 text-[13px] sm:grid-cols-2">
            <Detail label="Name" value={user?.display_name ?? "—"} />
            <Detail label="Email" value={user?.email ?? "—"} mono />
            <Detail label="Signed in since" value={formatDateTime(user?.created_at)} />
            <Detail label="User ID" value={user?.id ?? "—"} mono />
          </dl>
        </div>
      </CardContent>
    </Card>
  );
}

function Detail({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="flex items-baseline gap-2">
      <dt className="w-32 shrink-0 text-subtle">{label}</dt>
      <dd className={mono ? "truncate font-mono text-xs text-fg" : "text-fg"}>{value}</dd>
    </div>
  );
}

function SessionsCard({ userEmail }: { userEmail?: string }) {
  const router = useRouter();
  const [busy, setBusy] = useState(false);

  async function signOutEverywhere() {
    setBusy(true);
    try {
      await api.revokeAllSessions();
      toast.success("All sessions revoked");
      router.push("/login");
    } catch (error) {
      toast.error(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Sessions</CardTitle>
        <CardDescription>
          Browser sessions are HttpOnly cookies; this device is one of them.
        </CardDescription>
      </CardHeader>
      <CardContent className="pb-5">
        <div className="flex flex-wrap items-center gap-4 rounded-md border border-line bg-raised px-4 py-3">
          <Laptop className="size-4 text-subtle" aria-hidden />
          <div className="min-w-0">
            <p className="text-[13px] font-medium">This device</p>
            <p className="truncate text-xs text-subtle">
              {userEmail ? `signed in as ${userEmail}` : "active now"}
            </p>
          </div>
          <Button
            variant="secondary"
            size="sm"
            className="ml-auto"
            disabled={busy}
            onClick={() => void signOutEverywhere()}
          >
            <LogOut />
            Sign out everywhere
          </Button>
        </div>
        <p className="mt-3 flex items-start gap-2 text-xs leading-relaxed text-subtle">
          <ShieldCheck className="mt-0.5 size-3.5 shrink-0" aria-hidden />
          “Sign out everywhere” revokes every issued session for your account —
          you will need to sign in with Google again on all devices.
        </p>
      </CardContent>
    </Card>
  );
}

function ThemeCard() {
  const [theme, setTheme] = useState<"dark" | "light">(
    () => (typeof window !== "undefined" && localStorage.theme === "light" ? "light" : "dark"),
  );

  function pick(next: "dark" | "light") {
    setTheme(next);
    document.documentElement.classList.toggle("dark", next === "dark");
    localStorage.setItem("theme", next);
    window.dispatchEvent(
      new CustomEvent("stein-gate:theme", { detail: next }),
    );
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Theme</CardTitle>
        <CardDescription>Dark is the default; light follows here.</CardDescription>
      </CardHeader>
      <CardContent className="flex gap-2 pb-5">
        {(["dark", "light"] as const).map((value) => (
          <button
            key={value}
            type="button"
            onClick={() => pick(value)}
            aria-pressed={theme === value}
            className={`flex items-center gap-2 rounded-md border px-3.5 py-2 text-[13px] transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent ${
              theme === value
                ? "border-accent/60 bg-accent-soft text-fg"
                : "border-line bg-raised text-muted hover:text-fg"
            }`}
          >
            {value === "dark" ? (
              <Moon className="size-4" aria-hidden />
            ) : (
              <Sun className="size-4" aria-hidden />
            )}
            {value === "dark" ? "Dark" : "Light"}
          </button>
        ))}
      </CardContent>
    </Card>
  );
}

function DangerCard({ userEmail }: { userEmail?: string }) {
  return (
    <Card className="border-danger/25">
      <CardHeader>
        <CardTitle className="text-danger">Danger zone</CardTitle>
        <CardDescription>
          Account deletion is not available in this build. If you no longer control this
          address{userEmail ? ` (${userEmail})` : ""}, contact an administrator —
          deleting connections or revoking credentials is the only self-service
          removal today.
        </CardDescription>
      </CardHeader>
    </Card>
  );
}
