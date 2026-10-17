"use client";

import Link from "next/link";
import { Suspense, useEffect } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowUpRight, ShieldCheck } from "lucide-react";
import { Wordmark } from "@/components/layout/wordmark";
import { Card } from "@/components/ui/card";
import { InlineAlert } from "@/components/ui/inline-alert";
import { useMe } from "@/lib/queries";

const errorCopy: Record<string, string> = {
  auth_failed: "Google sign-in did not complete. The authentication exchange failed.",
  access_denied: "Sign-in was cancelled at the Google consent screen.",
  rate_limited: "Too many sign-in attempts. Wait a moment and try again.",
  state_mismatch: "Sign-in could not be verified. Please try again.",
};

function LoginCard() {
  const params = useSearchParams();
  const router = useRouter();
  const { data: me } = useMe();

  const nextParam = params.get("next");
  const next =
    nextParam && nextParam.startsWith("/") && !nextParam.startsWith("//")
      ? nextParam
      : null;
  const authError = params.get("error");

  // Already signed in → straight to the app.
  useEffect(() => {
    if (me) router.replace(next ?? "/dashboard");
  }, [me, next, router]);

  const loginUrl = `/auth/google/login${next ? `?next=${encodeURIComponent(next)}` : ""}`;

  return (
    <Card className="w-full max-w-sm px-6 py-8">
      <div className="flex flex-col items-center text-center">
        <Wordmark className="text-base" />
        <p className="mt-2 max-w-[26ch] text-[13px] leading-relaxed text-muted">
          Connect MCP servers and hand out scoped gateway credentials — from one
          place.
        </p>
      </div>

      {authError ? (
        <div className="mt-6">
          <InlineAlert
            title="Sign-in failed"
            message={
              errorCopy[authError] ??
              `Sign-in failed (${authError}). Try again or contact your administrator.`
            }
          />
        </div>
      ) : null}

      <a
        href={loginUrl}
        aria-label="Continue with Google"
        className="mt-6 flex h-10 w-full items-center justify-center gap-2.5 rounded-md border border-line bg-raised text-sm font-medium text-fg transition hover:border-fg/20 hover:bg-raised/70 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
      >
        <GoogleG />
        Continue with Google
      </a>

      <p className="mt-5 flex items-start gap-1.5 text-xs leading-relaxed text-subtle">
        <ShieldCheck className="mt-0.5 size-3.5 shrink-0" aria-hidden />
        Sessions are HttpOnly cookies issued by the gateway. Nothing is stored in
        the browser.
      </p>

      <div className="mt-6 flex items-center justify-center gap-4 border-t border-line pt-4 text-xs text-subtle">
        <Link
          href="/settings"
          className="rounded transition hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
        >
          Settings
        </Link>
        <span aria-hidden>·</span>
        <a
          href="/docs/mol"
          className="inline-flex items-center gap-0.5 rounded transition hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
        >
          Manual of operation
          <ArrowUpRight className="size-3" aria-hidden />
        </a>
      </div>
    </Card>
  );
}

function GoogleG() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden>
      <path
        fill="#EA4335"
        d="M12 5.04c1.7 0 3.23.59 4.43 1.74l3.3-3.3C17.72 1.6 15.09.5 12 .5 7.43.5 3.5 3.12 1.63 6.93l3.85 2.99C6.4 7.22 8.98 5.04 12 5.04Z"
      />
      <path
        fill="#4285F4"
        d="M23.5 12.27c0-.86-.08-1.68-.22-2.47H12v4.68h6.46a5.53 5.53 0 0 1-2.4 3.62l3.72 2.89c2.18-2.01 3.72-4.98 3.72-8.72Z"
      />
      <path
        fill="#FBBC05"
        d="M5.48 14.08a7.04 7.04 0 0 1 0-4.16L1.63 6.93a11.5 11.5 0 0 0 0 10.14l3.85-2.99Z"
      />
      <path
        fill="#34A853"
        d="M12 23.5c3.09 0 5.68-1.02 7.58-2.77l-3.72-2.89c-1.03.7-2.36 1.12-3.86 1.12-3.02 0-5.6-2.18-6.52-4.88l-3.85 2.99C3.5 20.88 7.43 23.5 12 23.5Z"
      />
    </svg>
  );
}

export function LoginForm() {
  return (
    <Suspense
      fallback={
        <Card className="h-80 w-full max-w-sm animate-pulse bg-raised/50" />
      }
    >
      <LoginCard />
    </Suspense>
  );
}
