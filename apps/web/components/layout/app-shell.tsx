"use client";

import { useEffect } from "react";
import { useRouter } from "next/navigation";
import { ApiError } from "@/lib/api/client";
import { useMe } from "@/lib/queries";
import { Sidebar } from "@/components/layout/sidebar";
import { Header } from "@/components/layout/header";
import { InlineAlert } from "@/components/ui/inline-alert";
import { PageSpinner } from "@/components/ui/spinner";
import { TooltipProvider } from "@/components/ui/tooltip";

/**
 * Authenticated shell. 401 from /api/v1/me → /login?next=<current path>,
 * preserving ?next= so sign-in returns the user to where they were.
 */
export function AppShell({ children }: { children: React.ReactNode }) {
  const router = useRouter();
  const { status, error, refetch, isRefetching } = useMe();
  const unauthorized = error instanceof ApiError && error.status === 401;

  useEffect(() => {
    if (!unauthorized) return;
    const next = `${window.location.pathname}${window.location.search}`;
    const target = next.startsWith("/")
      ? `/login?next=${encodeURIComponent(next)}`
      : "/login";
    router.replace(target);
  }, [unauthorized, router]);

  if (status === "pending") {
    return (
      <div className="flex min-h-dvh items-center justify-center">
        <PageSpinner label="Checking session" />
      </div>
    );
  }

  if (unauthorized) {
    return (
      <div className="flex min-h-dvh items-center justify-center p-6">
        <InlineAlert
          title="Session expired"
          message="You need to sign in to continue."
          onRetry={() => void refetch()}
          retrying={isRefetching}
          className="max-w-md"
        />
      </div>
    );
  }

  if (error) {
    return (
      <div className="flex min-h-dvh items-center justify-center p-6">
        <InlineAlert
          message={error.message}
          onRetry={() => void refetch()}
          retrying={isRefetching}
          className="max-w-md"
        />
      </div>
    );
  }

  return (
    <TooltipProvider>
      <div className="flex min-h-dvh">
        <Sidebar />
        <div className="flex min-w-0 flex-1 flex-col">
          <Header />
          <main className="flex-1 px-4 py-6 lg:px-8">
            <div className="mx-auto w-full max-w-5xl">{children}</div>
          </main>
        </div>
      </div>
    </TooltipProvider>
  );
}
