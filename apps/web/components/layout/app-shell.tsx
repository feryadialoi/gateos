"use client";

import { AppShell as Frame, ErrorAlert, PageSpinner, Rail } from "designos";
import { Cable, Compass, LayoutGrid, Network, ScrollText, Settings } from "lucide-react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { useEffect } from "react";
import { Topbar } from "@/components/layout/topbar";
import { GateMark } from "@/components/layout/wordmark";
import { ApiError } from "@/lib/api/client";
import { errorMessage } from "@/lib/format";
import { useMe } from "@/lib/queries";

const pages = [
  { label: "Overview", href: "/dashboard", icon: LayoutGrid },
  { label: "Connections", href: "/connections", icon: Network },
  { label: "Gateway", href: "/gateway", icon: Cable },
  { label: "Explorer", href: "/explorer", icon: Compass },
  { label: "Activity", href: "/activity", icon: ScrollText },
];
const endPages = [{ label: "Settings", href: "/settings", icon: Settings }];

/**
 * Authenticated shell. 401 from /api/v1/me → /login?next=<current path>,
 * preserving ?next= so sign-in returns the user to where they were.
 */
export function AppShell({ children }: { children: React.ReactNode }) {
  const { status, error, isLoadingError, refetch, isRefetching } = useMe();
  const unauthorized = error instanceof ApiError && error.status === 401;

  useEffect(() => {
    if (!unauthorized) return;
    const next = `${window.location.pathname}${window.location.search}`;
    // A full load: it drops the loaded data, and pages kept in the background cannot ask for the session again.
    window.location.replace(`/login?next=${encodeURIComponent(next)}`);
  }, [unauthorized]);

  if (status === "pending") {
    return (
      <div className="grid min-h-dvh place-items-center">
        <PageSpinner label="Checking session" />
      </div>
    );
  }

  // Any other failed refresh keeps the page, and what the user typed on it.
  if (unauthorized || isLoadingError) {
    return (
      <div className="grid min-h-dvh place-items-center p-6">
        <ErrorAlert
          title={unauthorized ? "Session expired" : "Could not check your session"}
          message={unauthorized ? "Sign in again to continue." : errorMessage(error)}
          onRetry={() => void refetch()}
          retrying={isRefetching}
          className="w-full max-w-md"
        />
      </div>
    );
  }

  return <SignedInFrame>{children}</SignedInFrame>;
}

/** Reads the path only after sign-in, so the prerendered shell does not depend on the URL. */
function SignedInFrame({ children }: { children: React.ReactNode }) {
  const pathname = usePathname();
  const withActive =(items: typeof pages) =>
    items.map((item) => ({
      ...item,
      active: pathname === item.href || pathname.startsWith(`${item.href}/`),
    }));

  return (
    <Frame
      rail={
        <Rail
          brand={{ href: "/dashboard", label: "GateOS", mark: <GateMark /> }}
          items={withActive(pages)}
          endItems={withActive(endPages)}
          linkAs={Link}
          storageKey="gateos:rail"
        />
      }
      topbar={<Topbar />}
    >
      {children}
    </Frame>
  );
}
