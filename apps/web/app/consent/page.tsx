"use client";

/**
 * OAuth consent screen for MCP clients (coding agents).
 * A coding agent lands the browser here via /auth/client-app/authorize.
 * The user (SSO session) sees which app is asking and approves; the approval
 * issues a code that completes the agent's token exchange.
 */

import Link from "next/link";
import { useRouter } from "next/navigation";
import { useSearchParams } from "next/navigation";
import * as React from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { Check, ShieldAlert, X } from "lucide-react";
import { toast } from "sonner";

import { api, ApiError } from "@/lib/api/client";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Spinner } from "@/components/ui/spinner";

export default function ConsentPage() {
  return (
    <div className="flex min-h-svh items-center justify-center px-4">
      <Card className="w-full max-w-md">
        <React.Suspense
          fallback={
            <div className="flex justify-center py-6">
              <Spinner />
            </div>
          }
        >
          <React.Suspense fallback={null}>
            <ConsentBody />
          </React.Suspense>
        </React.Suspense>
      </Card>
    </div>
  );
}

function ConsentBody() {
  const searchParams = useSearchParams();
  const authzId = searchParams.get("authz_id");
  const initialError = searchParams.get("error");

  const info = useQuery({
    queryKey: ["client-app-consent", authzId],
    queryFn: () => api.getConnectedAppInfo(authzId as string),
    enabled: Boolean(authzId) && !initialError,
    retry: false,
    staleTime: 0,
  });

  const router = useRouter();
  const approve = useMutation({
    mutationFn: ({
      flowId,
      virtualServerId,
    }: {
      flowId: string;
      virtualServerId: string | null;
    }) => api.approveConnectedApp(flowId, virtualServerId),
    onSuccess: (result) => {
      toast.success("Approved — redirecting back to the client…");
      window.location.href = result.redirect_url;
    },
    onError: (error: unknown) => {
      toast.error(error instanceof Error ? error.message : "Approval failed.");
    },
  });

  const body = React.useMemo(() => {
    if (initialError) {
      return (
        <ErrorRequest message={initialError} />
      );
    }
    if (!authzId) {
      return (
        <ErrorRequest
          message="This consent link is missing its authorization reference."
        />
      );
    }
    if (info.isPending) {
      return (
        <div className="flex justify-center py-6">
          <Spinner />
        </div>
      );
    }
    if (info.isError) {
      return info.error instanceof ApiError && info.error.status === 401 ? (
        <SignInStep />
      ) : (
        <ErrorRequest
          message={info.error instanceof ApiError ? info.error.message : "Could not load the request."}
        />
      );
    }
    return (
      <RequestStep
        consent={info.data}
        approving={approve.isPending}
        onApprove={(virtualServerId) =>
          approve.mutate({ flowId: info.data.flow_id, virtualServerId })
        }
        onDeny={() => {
          toast.error("Request declined");
          router.push("/connections");
        }}
      />
    );
  }, [initialError, authzId, info, approve, router]);

  return (
    <>{body}</>
  );
}

function RequestStep({
  consent,
  approving,
  onApprove,
  onDeny,
}: {
  consent: {
    client_name: string;
    scopes: string;
    redirect_uri: string;
    virtual_servers?: { id: string; name: string }[];
  };
  approving: boolean;
  onApprove: (virtualServerId: string | null) => void;
  onDeny: () => void;
}) {
  const [scope, setScope] = React.useState<string>("all");
  return (
    <>
      <CardHeader>
        <CardTitle>Connect an MCP client</CardTitle>
        <CardDescription>
          <span className="font-medium text-fg">{consent.client_name}</span> wants to
          execute tools from your connections through GateOS.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <dl className="mb-5 space-y-2 rounded-md border border-line bg-raised px-3.5 py-3 text-[13px]">
          <div className="flex justify-between gap-3">
            <dt className="text-subtle">App</dt>
            <dd className="font-medium text-fg">{consent.client_name}</dd>
          </div>
          <div className="flex justify-between gap-3">
            <dt className="text-subtle">Access scope</dt>
            <dd>
              <Badge variant="info">{consent.scopes}</Badge>
            </dd>
          </div>
          <div className="flex flex-col gap-1">
            <dt className="text-subtle">Redirects back to</dt>
            <dd className="break-all font-mono text-xs text-muted">{consent.redirect_uri}</dd>
          </div>
          {(consent.virtual_servers?.length ?? 0) > 0 ? (
            <div className="flex flex-col gap-1.5 pt-1">
              <dt className="text-subtle">Limit access to</dt>
              <dd>
                <select
                  aria-label="Limit access"
                  value={scope}
                  onChange={(event) => setScope(event.target.value)}
                  className="h-8 w-full rounded-md border border-line bg-surface px-2 text-[13px] text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                >
                  <option value="all">All connections (everything I own)</option>
                  {consent.virtual_servers?.map((server) => (
                    <option key={server.id} value={server.id}>
                      {server.name}
                    </option>
                  ))}
                </select>
              </dd>
              <p className="text-xs text-subtle">
                Choosing one virtual server restricts the agent to that server&apos;s
                capabilities.
              </p>
            </div>
          ) : null}
        </dl>
        <p className="mb-5 text-[12px] text-subtle">
          Approving issues tokens bound to your GateOS account. Revoke any time
          under Gateway → Connected apps.
        </p>
        <div className="grid grid-cols-2 gap-2">
          <Button variant="secondary" onClick={onDeny}>
            <X />
            Deny
          </Button>
          <Button
            disabled={approving}
            onClick={() => onApprove(scope === "all" ? null : scope)}
          >
            {approving ? <Spinner /> : <Check />}
            Approve
          </Button>
        </div>
      </CardContent>
    </>
  );
}

function SignInStep() {
  const searchParams = useSearchParams();
  const search = searchParams.toString();
  return (
    <>
      <CardHeader>
        <CardTitle>Sign in to continue</CardTitle>
        <CardDescription>
          An MCP client is requesting access to your tools. Sign in first and the
          consent screen reopens.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <Button className="w-full">
          <Link href={`/auth/google/login?next=${encodeURIComponent(`/auth/client-app/authorize?${search}`)}`}>
            Continue with Google
          </Link>
        </Button>
      </CardContent>
    </>
  );
}

function ErrorRequest({ message }: { message: string }) {
  return (
    <>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <ShieldAlert className="size-4 text-danger" aria-hidden />
          Connection request failed
        </CardTitle>
        <CardDescription>{message}</CardDescription>
      </CardHeader>
      <CardContent>
        <Button variant="secondary" className="w-full">
          <Link href="/connections">Back to GateOS</Link>
        </Button>
      </CardContent>
    </>
  );
}
