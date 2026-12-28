"use client";

import { Button, ErrorAlert, Note, Panel, Skeleton } from "designos";
import { ShieldCheck } from "lucide-react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense, useEffect } from "react";
import { Wordmark } from "@/components/layout/wordmark";
import { useMe } from "@/lib/queries";

const errorCopy: Record<string, string> = {
  auth_failed: "Google sign-in did not complete. Try again.",
  access_denied: "You cancelled the sign-in at Google.",
  rate_limited: "Too many sign-in attempts. Wait a moment and try again.",
  state_mismatch: "The sign-in could not be verified. Try again.",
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
    <Panel className="w-full max-w-sm p-7!">
      <h1>
        <Wordmark className="text-xl" />
      </h1>
      <p className="mt-3 text-sm text-muted">Sign in to connect MCP servers and give your clients one endpoint for all of them.</p>

      {authError ? (
        <ErrorAlert
          className="mt-5"
          title="Sign-in failed"
          message={errorCopy[authError] ?? `Reason: ${authError}. Try again or contact your administrator.`}
        />
      ) : null}

      <Button asChild size="lg" className="mt-6 w-full">
        <a href={loginUrl}>
          <GoogleG />
          Continue with Google
        </a>
      </Button>

      <Note className="mt-5" icon={<ShieldCheck aria-hidden />}>
        Your session is a cookie that scripts on the page cannot read.
      </Note>
      <p className="mt-5 border-t border-line pt-4 text-[13px]">
        <Link href="/docs/mol" className="ds-link">
          Read the manual
        </Link>
      </p>
    </Panel>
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
    <Suspense fallback={<Skeleton className="h-80 w-full max-w-sm" />}>
      <LoginCard />
    </Suspense>
  );
}
