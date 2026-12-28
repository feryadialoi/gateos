"use client";

/**
 * OAuth consent screen for MCP clients (coding agents).
 * A coding agent lands the browser here via /auth/client-app/authorize.
 * The user (SSO session) sees which app is asking and approves; the approval
 * issues a code that completes the agent's token exchange.
 */

import { useMutation, useQuery } from "@tanstack/react-query";
import { Button, Chip, Detail, Details, ErrorAlert, PageSpinner, Panel } from "designos";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Suspense } from "react";
import { toast } from "sonner";
import { Wordmark } from "@/components/layout/wordmark";
import { api, ApiError } from "@/lib/api/client";
import { errorMessage } from "@/lib/format";

export default function ConsentPage() {
  return (
    <div className="grid min-h-svh place-items-center px-4 py-10">
      <div className="w-full max-w-md">
        <Wordmark className="mb-5" />
        <Suspense fallback={<PageSpinner />}>
          <ConsentBody />
        </Suspense>
      </div>
    </div>
  );
}

function ConsentBody() {
  const searchParams = useSearchParams();
  const router = useRouter();
  const authzId = searchParams.get("authz_id");
  const initialError = searchParams.get("error");

  const info = useQuery({
    queryKey: ["client-app-consent", authzId],
    queryFn: () => api.getConnectedAppInfo(authzId as string),
    enabled: Boolean(authzId) && !initialError,
    retry: false,
    staleTime: 0,
  });

  const approve = useMutation({
    mutationFn: (flowId: string) => api.approveConnectedApp(flowId),
    onSuccess: (result) => {
      toast.success("Approved. Returning to the client…");
      window.location.href = result.redirect_url;
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  if (initialError) return <RequestFailed message={initialError} />;
  if (!authzId) return <RequestFailed message="This link is incomplete. Start the sign-in from your MCP client again." />;
  if (info.isPending) return <PageSpinner label="Loading the request" />;
  if (info.isLoadingError) {
    return info.error instanceof ApiError && info.error.status === 401 ? (
      <Panel title="Sign in to continue" description="An MCP client asks for access to your tools. After you sign in, you can approve or deny it.">
        <Button asChild variant="primary" className="w-full">
          <a href={`/auth/google/login?next=${encodeURIComponent(`/consent?${searchParams}`)}`}>Continue with Google</a>
        </Button>
      </Panel>
    ) : info.error instanceof ApiError && info.error.status < 500 ? (
      <RequestFailed message={errorMessage(info.error)} />
    ) : (
      <ErrorAlert title="Could not load the request" message={errorMessage(info.error)} onRetry={() => void info.refetch()} />
    );
  }

  const { client_name, scopes, redirect_uri, flow_id } = info.data;
  return (
    <Panel title={`Allow ${client_name}?`} description="It asks to use the tools of your connections through GateOS.">
      <Details className="grid-cols-1!">
        <Detail label="Access">
          <Chip>{scopes}</Chip>
        </Detail>
        <Detail label="Returns to">
          <span className="font-mono text-xs">{redirect_uri}</span>
        </Detail>
      </Details>
      <p className="my-4 text-[13px] text-muted">You can revoke this at any time on the Gateway page, under Connected apps.</p>
      <div className="grid grid-cols-2 gap-2">
        <Button
          onClick={() => {
            toast("Request denied");
            router.push("/connections");
          }}
        >
          Deny
        </Button>
        <Button variant="primary" disabled={approve.isPending || approve.isSuccess} onClick={() => approve.mutate(flow_id)}>
          {approve.isPending ? "Approving…" : "Approve"}
        </Button>
      </div>
    </Panel>
  );
}

function RequestFailed({ message }: { message: string }) {
  return (
    <Panel>
      <ErrorAlert title="This request cannot continue" message={message} />
      <Button asChild className="mt-3 w-full">
        <Link href="/connections">Go to GateOS</Link>
      </Button>
    </Panel>
  );
}
