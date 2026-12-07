"use client";

import { useState } from "react";
import {
  Cable,
  Code2,
  KeyRound,
  ListTree,
  Plus,
  Search,
  ShieldAlert,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { errorMessage, formatDateTime, relativeTime } from "@/lib/format";
import {
  useConnectedApps,
  useGatewayCredentials,
  useGatewayMutations,
  useGatewaySettings,
  useRevokeConnectedApp,
  useUpdateGatewaySettings,
} from "@/lib/queries";
import type { ToolExposure } from "@/lib/api/types";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { CopyButton, CopyValue } from "@/components/ui/copy-button";
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { InlineAlert } from "@/components/ui/inline-alert";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";

export function GatewayPage() {
  const credentials = useGatewayCredentials();
  const [createOpen, setCreateOpen] = useState(false);
  const [revokeTarget, setRevokeTarget] = useState<string | null>(null);

  if (credentials.isError) {
    return (
      <InlineAlert
        message={errorMessage(credentials.error)}
        onRetry={() => void credentials.refetch()}
        retrying={credentials.isRefetching}
      />
    );
  }

  const items = credentials.data ?? [];

  return (
    <div className="space-y-6">
      <p className="text-[13px] text-muted">
        Gateway credentials are Bearer tokens MCP clients use to reach{" "}
        <span className="font-mono text-xs text-fg">/mcp</span>. Every tool on
        every enabled connection is served behind them.
      </p>

      <EndpointCard />
      <ToolExposureCard />
      <ConnectedAppsCard />

      <Card>
        <CardHeader className="flex-row items-center justify-between">
          <div>
            <CardTitle>Credentials</CardTitle>
            <CardDescription>
              Tokens are shown once at creation, then only as a prefix.
            </CardDescription>
          </div>
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <Plus />
            Create
          </Button>
        </CardHeader>
        <CardContent className="pb-4">
          {credentials.isPending ? (
            <div className="space-y-2" aria-busy>
              {Array.from({ length: 2 }).map((_, i) => (
                <Skeleton key={i} className="h-12 w-full rounded-md" />
              ))}
            </div>
          ) : items.length === 0 ? (
            <EmptyState
              icon={KeyRound}
              title="No gateway credentials"
              description="Without a credential no MCP client can call the gateway. Create one and paste it into your client's MCP config."
              action={<Button onClick={() => setCreateOpen(true)}>Create credential</Button>}
              hint="Credentials never carry your upstream tokens — they authorize your client only."
            />
          ) : (
            <ul className="overflow-hidden rounded-md border border-line">
              {items.map((cred) => (
                <li
                  key={cred.id}
                  className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-line px-3.5 py-3 last:border-b-0"
                >
                  <div className="min-w-0 flex-1">
                    <p className="flex items-center gap-2 text-[13px] font-medium">
                      <span className="truncate">{cred.name}</span>
                      {cred.revoked ? (
                        <Badge variant="danger">Revoked</Badge>
                      ) : (
                        <Badge variant="success">Active</Badge>
                      )}
                    </p>
                    <p className="tnum mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-subtle">
                      <span className="font-mono">{cred.token_prefix}</span>
                      <span>created {relativeTime(cred.created_at)}</span>
                      <span>
                        last used{" "}
                        {cred.last_used_at ? relativeTime(cred.last_used_at) : "never"}
                      </span>
                      {cred.expires_at ? (
                        <span>expires {formatDateTime(cred.expires_at)}</span>
                      ) : (
                        <span>no expiry</span>
                      )}
                    </p>
                  </div>
                  {!cred.revoked ? (
                    <Button
                      variant="destructive"
                      size="sm"
                      onClick={() => setRevokeTarget(cred.id)}
                    >
                      <Trash2 />
                      Revoke
                    </Button>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
        </CardContent>
      </Card>

      <ConnectClientCard />

      <CreateDialog open={createOpen} onOpenChange={setCreateOpen} />
      <RevokeDialog id={revokeTarget} onClose={() => setRevokeTarget(null)} />
    </div>
  );
}

function mcpEndpoint(): string {
  const configured = process.env.NEXT_PUBLIC_MCP_BASE_URL;
  if (configured) return `${configured.replace(/\/+$/, "")}/mcp`;
  if (typeof window === "undefined") return "http://127.0.0.1:8180/mcp";
  const { protocol, hostname, port } = window.location;
  if (port === "4300") return `${protocol}//${hostname}:8180/mcp`;
  return `${protocol}//${hostname}${port ? `:${port}` : ""}/mcp`;
}

function EndpointCard() {
  const dev = mcpEndpoint();
  return (
    <Card>
      <CardHeader>
        <CardTitle>Protocol endpoint</CardTitle>
        <CardDescription>MCP clients speak JSON-RPC here.</CardDescription>
      </CardHeader>
      <CardContent className="flex flex-wrap items-center gap-2 pb-5">
        <CopyValue value={dev} />
        <span className="text-xs text-subtle">
          replace the host with your deployment URL in other environments
        </span>
      </CardContent>
    </Card>
  );
}

const EXPOSURE_OPTIONS: {
  value: ToolExposure;
  icon: typeof Search;
  title: string;
  body: string;
}[] = [
  {
    value: "full",
    icon: ListTree,
    title: "Full list",
    body: "tools/list returns every tool on every enabled connection.",
  },
  {
    value: "search",
    icon: Search,
    title: "Tool search",
    body: "tools/list returns gateos__search_tools and gateos__call_tool only. The agent searches for the tools it needs, so its context window stays small.",
  },
  {
    value: "code",
    icon: Code2,
    title: "Code mode",
    body: "tools/list returns gateos__search_tools and gateos__run_code only. The agent writes one JavaScript program that calls several tools, and only its result comes back.",
  },
];

const EXPOSURE_SAVED: Record<ToolExposure, string> = {
  full: "Full tool list on.",
  search: "Tool search on.",
  code: "Code mode on.",
};

function ToolExposureCard() {
  const settings = useGatewaySettings();
  const update = useUpdateGatewaySettings();
  const current = settings.data?.tool_exposure;

  function choose(value: ToolExposure) {
    if (value === current || update.isPending) return;
    toast.promise(update.mutateAsync({ tool_exposure: value }), {
      loading: "Saving…",
      success: `${EXPOSURE_SAVED[value]} Reconnect your MCP clients to reload the tool list.`,
      error: (error: unknown) => errorMessage(error),
    });
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Tool exposure</CardTitle>
        <CardDescription>
          How <span className="font-mono text-xs">/mcp</span> presents your tools
          to MCP clients.
        </CardDescription>
      </CardHeader>
      <CardContent className="pb-5">
        {settings.isError ? (
          <InlineAlert
            message={errorMessage(settings.error)}
            onRetry={() => void settings.refetch()}
            retrying={settings.isRefetching}
          />
        ) : settings.isPending ? (
          <Skeleton className="h-20 w-full rounded-md" />
        ) : (
          <div role="radiogroup" aria-label="Tool exposure" className="grid gap-2 sm:grid-cols-3">
            {EXPOSURE_OPTIONS.map((option) => {
              const selected = option.value === current;
              const Icon = option.icon;
              return (
                <button
                  key={option.value}
                  type="button"
                  role="radio"
                  aria-checked={selected}
                  disabled={update.isPending}
                  onClick={() => choose(option.value)}
                  className={cn(
                    "flex items-start gap-3 rounded-md border px-3.5 py-3 text-left transition-colors disabled:opacity-60",
                    selected
                      ? "border-accent bg-accent-soft"
                      : "border-line hover:bg-raised",
                  )}
                >
                  <Icon className="mt-0.5 size-4 shrink-0 text-subtle" aria-hidden />
                  <span className="min-w-0">
                    <span className="flex items-center gap-2 text-[13px] font-medium">
                      {option.title}
                      {selected ? <Badge variant="success">Active</Badge> : null}
                    </span>
                    <span className="mt-0.5 block text-xs leading-relaxed text-subtle">
                      {option.body}
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </CardContent>
    </Card>
  );
}

function ConnectClientCard() {
  const config = `{
  "mcpServers": {
    "gateos": {
      "url": "${mcpEndpoint()}",
      "headers": {
        "Authorization": "Bearer go_..."
      }
    }
  }
}`;

  return (
    <Card>
      <CardHeader className="flex-row items-center justify-between">
        <div>
          <CardTitle>Connect a client</CardTitle>
          <CardDescription>
            Example MCP client configuration.
          </CardDescription>
        </div>
        <CopyButton look="text" value={config} label="Copy JSON" />
      </CardHeader>
      <CardContent className="pb-5">
        <pre className="tnum overflow-x-auto rounded-md border border-line bg-raised p-3.5 font-mono text-xs leading-relaxed">
          {config}
        </pre>
        <p className="mt-3 flex items-start gap-2 text-xs leading-relaxed text-subtle">
          <ShieldAlert className="mt-0.5 size-3.5 shrink-0" aria-hidden />
          Replace <span className="font-mono">go_...</span> with a real credential
          — the raw token is only shown once when created.
        </p>
      </CardContent>
    </Card>
  );
}

function CreateDialog({
  open,
  onOpenChange,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { create } = useGatewayMutations();
  const [name, setName] = useState("");
  const [expiry, setExpiry] = useState("");
  const [created, setCreated] = useState<{ token: string; name: string } | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function submit() {
    if (!name.trim()) {
      setError("Name is required");
      return;
    }
    const result = await create.mutateAsync({
      name: name.trim(),
      expires_at: expiry ? new Date(expiry).toISOString() : null,
    });
    setCreated({ token: result.token, name: result.name });
    onOpenChange(false);
  }

  function reset() {
    setName("");
    setExpiry("");
    setError(null);
    setCreated(null);
  }

  return (
    <Dialog
      open={open || created !== null}
      onOpenChange={(next) => {
        if (!next) reset();
        onOpenChange(next);
      }}
    >
      {created ? (
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Credential created</DialogTitle>
            <DialogDescription>
              Copy “{created.name}” now. For security the full token is shown
              exactly once — closing this window loses it forever.
            </DialogDescription>
          </DialogHeader>
          <DialogBody>
            <p className="font-mono text-sm leading-relaxed text-fg">
              {created.token}
              <CopyButton value={created.token} label="Copy token" className="ml-2" />
            </p>
          </DialogBody>
          <DialogFooter>
            <Button onClick={() => { reset(); toast.success("Credential saved for use"); }}>
              Done, I stored it safely
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : (
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Create gateway credential</DialogTitle>
            <DialogDescription>
              Give the key a name that identifies the client that will use it.
            </DialogDescription>
          </DialogHeader>
          <DialogBody>
            <form
              className="grid gap-4"
              onSubmit={(event) => {
                event.preventDefault();
                void submit().catch((e: unknown) =>
                  setError(e instanceof Error ? e.message : "Create failed"),
                );
              }}
            >
              <div className="grid gap-1.5">
                <Label htmlFor="cred-name">Name</Label>
                <Input
                  id="cred-name"
                  value={name}
                  onChange={(e) => {
                    setName(e.target.value);
                    setError(null);
                  }}
                  placeholder="e.g. My Claude Key"
                  maxLength={100}
                  autoFocus
                />
              </div>
              <div className="grid gap-1.5">
                <Label htmlFor="cred-expiry">Expiry (optional)</Label>
                <Input
                  id="cred-expiry"
                  type="datetime-local"
                  value={expiry}
                  onChange={(e) => setExpiry(e.target.value)}
                />
              </div>
            </form>
            {error ? (
              <p role="alert" className="mt-1 text-[13px] text-danger">
                {error}
              </p>
            ) : null}
          </DialogBody>
          <DialogFooter>
            <Button variant="secondary" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button onClick={() => void submit()} disabled={create.isPending}>
              {create.isPending ? "Creating…" : "Create credential"}
            </Button>
          </DialogFooter>
        </DialogContent>
      )}
    </Dialog>
  );
}

function RevokeDialog({
  id,
  onClose,
}: {
  id: string | null;
  onClose: () => void;
}) {
  const { revoke } = useGatewayMutations();
  const cred = (useGatewayCredentials().data ?? []).find((c) => c.id === id);

  return (
    <Dialog open={id !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Revoke “{cred?.name ?? "credential"}”?</DialogTitle>
          <DialogDescription>
            Clients using this key will immediately receive 401 responses.
            Revocation cannot be undone — create a new credential instead.
          </DialogDescription>
        </DialogHeader>
        <DialogBody>
          <p className="flex items-center gap-2 rounded-md border border-line bg-raised px-3 py-2 text-[13px] text-muted">
            <Cable className="size-3.5 shrink-0 text-subtle" aria-hidden />
            Active MCP sessions die mid-stream.
          </p>
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="destructive-solid"
            disabled={revoke.isPending}
            onClick={() => {
              if (!id) return;
              void revoke
                .mutateAsync(id)
                .then(() => {
                  toast.success("Credential revoked");
                  onClose();
                })
                .catch((error: unknown) => toast.error(errorMessage(error)));
            }}
          >
            Revoke credential
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/* ----------------------------------------------------------------------- */
/* Connected apps: coding agents signed in through OAuth SSO (GrantView).  */
/* ----------------------------------------------------------------------- */
function ConnectedAppsCard() {
  const items = useConnectedApps();
  return (
    <Card>
      <CardHeader>
        <CardTitle>Connected apps</CardTitle>
        <CardDescription>
          Coding agents signed in with OAuth SSO. They authenticate with rotating
          bearer tokens tied to your account; revoke to cut access.
        </CardDescription>
      </CardHeader>
      <CardContent className="pb-5">
        {items.isPending ? (
          <div className="space-y-2">
            <Skeleton className="h-12 w-full" />
            <Skeleton className="h-12 w-full" />
          </div>
        ) : (items.data ?? []).length === 0 ? (
          <p className="rounded-md border border-line bg-raised px-3.5 py-3 text-[13px] text-muted">
            No connected apps yet. Point an MCP client at{" "}
            <span className="font-mono text-xs text-fg">/mcp</span> and it can
            sign in through your account with OAuth.
          </p>
        ) : (
          <ul className="overflow-hidden rounded-md border border-line">
            {(items.data ?? []).map((app) => (
              <li
                key={app.id}
                className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-line px-3.5 py-3 last:border-b-0"
              >
                <div className="min-w-0 flex-1">
                  <p className="flex items-center gap-2 text-[13px] font-medium">
                    <span className="truncate">{app.client_name}</span>
                    {app.revoked_at ? (
                      <Badge variant="danger">Revoked</Badge>
                    ) : (
                      <Badge variant="success">Active</Badge>
                    )}
                  </p>
                  <p className="tnum mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-subtle">
                    <span>scope {app.scopes}</span>
                    <span>created {relativeTime(app.created_at)}</span>
                    <span>
                      last used{" "}
                      {app.last_used_at ? relativeTime(app.last_used_at) : "never"}
                    </span>
                    <span>expires {formatDateTime(app.expires_at)}</span>
                  </p>
                </div>
                {!app.revoked_at ? (
                  <RevokeAppButton appId={app.id} name={app.client_name} />
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  );
}

function RevokeAppButton({ appId, name }: { appId: string; name: string }) {
  const revoke = useRevokeConnectedApp();
  return (
    <Button
      variant="secondary"
      size="sm"
      disabled={revoke.isPending}
      onClick={() =>
        toast.promise(revoke.mutateAsync(appId), {
          loading: "Revoking…",
          success: `${name} revoked`,
          error: (error: unknown) => errorMessage(error),
        })
      }
    >
      <ShieldAlert />
      Revoke app
    </Button>
  );
}
