"use client";

import Link from "next/link";
import { useParams, useRouter, useSearchParams } from "next/navigation";
import * as React from "react";
import { useState } from "react";
import {
  ArrowLeft,
  CircleCheck,
  CircleX,
  DoorOpen,
  KeyRound,
  Layers,
  Loader,
  Ellipsis,
  Network,
  Pencil,
  PlugZap,
  PowerOff,
  RefreshCw,
  ShieldOff,
  Trash2,
  Wrench,
} from "lucide-react";
import { toast } from "sonner";
import { errorMessage, formatDateTime, relativeTime, truncate } from "@/lib/format";
import type { CapabilitySnapshot } from "@/lib/api/types";
import { api } from "@/lib/api/client";
import {
  useCapabilities,
  useConnection,
  useConnectionMutations,
} from "@/lib/queries";
import { Button, LinkButton } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { CopyValue } from "@/components/ui/copy-button";
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { InlineAlert } from "@/components/ui/inline-alert";
import { Input, Textarea } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";

export function ConnectionDetail() {
  const params = useParams<{ id: string }>();
  const id = params.id;
  const searchParams = useSearchParams();
  const connection = useConnection(id);
  const capabilities = useCapabilities(id);

  // Post-authorization feedback (redirect target of the provider OAuth callback).
  const authorizedFlag = searchParams.get("authorized");
  React.useEffect(() => {
    if (authorizedFlag === "1") {
      toast.success("Provider connected — tools are being imported.");
    }
  }, [authorizedFlag]);

  // Auto-discovery: a connection without a captured snapshot (fresh create or
  // failed post-authorization import) runs the handshake once on first visit.
  // Once-only per page mount — failures fall back to the manual button.
  const autoImportedFor = React.useRef<string | null>(null);
  const { enable, disable, remove, test, refresh } = useConnectionMutations(id);
  React.useEffect(() => {
    if (autoImportedFor.current === id) return;
    if (
      connection.data &&
      capabilities.data &&
      connection.data.enabled &&
      !capabilities.data.captured_at
    ) {
      autoImportedFor.current = id;
      void refresh.mutateAsync(connection.data.id).catch(() => {
        autoImportedFor.current = null;
      });
    }
  }, [id, connection.data, capabilities.data, refresh]);
  const [editOpen, setEditOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);

  if (connection.isPending) {
    return (
      <div className="space-y-4" aria-busy>
        <Skeleton className="h-9 w-64" />
        <Skeleton className="h-40 w-full rounded-lg" />
        <Skeleton className="h-64 w-full rounded-lg" />
      </div>
    );
  }

  if (connection.isError) {
    const notFound = connection.error instanceof Error && connection.error.message.includes("not found");
    return notFound ? (
      <EmptyState
        icon={Network}
        title="Connection not found"
        description="This connection does not exist, or it belongs to another account. Foreign resources are indistinguishable from missing ones by design."
        action={
          <LinkButton href="/connections" variant="secondary">
            <ArrowLeft />
            Back to connections
          </LinkButton>
        }
      />
    ) : (
      <InlineAlert
        message={errorMessage(connection.error)}
        onRetry={() => void connection.refetch()}
        retrying={connection.isRefetching}
      />
    );
  }

  const conn = connection.data;
  const snapshot = capabilities.data;

  function testNow() {
    toast.promise(test.mutateAsync(conn.id), {
      loading: "Testing connection…",
      success: (result) =>
        result.ok
          ? `Healthy · ${result.latency_ms ?? "?"} ms${result.server_info ? ` · ${result.server_info.name}` : ""}`
          : `Failed: ${result.error?.message ?? "unknown error"}`,
      error: (error: unknown) => errorMessage(error),
    });
  }

  return (
    <div className="space-y-6">
      {/* Header */}
      <div className="flex flex-wrap items-center gap-3">
        <Link
          href="/connections"
          className="inline-flex items-center gap-1.5 rounded-md text-[13px] text-muted transition hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
        >
          <ArrowLeft className="size-3.5" aria-hidden />
          Connections
        </Link>
        <div className="min-w-0 flex-1">
          <h2 className="flex items-center gap-2 text-lg font-semibold tracking-tight">
            <span className="truncate">{conn.display_name}</span>
            <DetailStatusBadge
              enabled={conn.enabled}
              status={conn.status}
              lastTestOk={conn.last_test_ok ?? null}
            />
          </h2>
          <p className="truncate text-[13px] text-muted">
            {conn.description ??
              `MCP server at ${truncate(conn.server_url, 56)}`}
          </p>
        </div>

        <div className="flex items-center gap-2">
          {conn.auth_type === "oauth" && !conn.has_credential ? (
            <Button
              variant="default"
              size="sm"
              onClick={() =>
                toast.promise(api.startAuthorization(conn.id), {
                  loading: "Talking to the provider…",
                  success: (started: { authorization_url: string; provider: string; scope: string }) => {
                    window.location.href = started.authorization_url;
                    return "Redirecting to provider sign-in…";
                  },
                  error: (error: unknown) => errorMessage(error),
                })
              }
            >
              <PlugZap />
              Authorize with provider
            </Button>
          ) : null}
          <Button variant="secondary" size="sm" onClick={testNow}>
            <PlugZap />
            Test
          </Button>
          <Button
            variant="secondary"
            size="sm"
            onClick={() =>
              toast.promise(refresh.mutateAsync(conn.id), {
                loading: "Discovering capabilities…",
                success: (snap) => `Imported ${snap.tools.length} tools`,
                error: (error: unknown) => errorMessage(error),
              })
            }
          >
            <RefreshCw />
            Refresh capabilities
          </Button>

          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon" aria-label="More actions">
                <Ellipsis />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent>
              <DropdownMenuItem onSelect={() => setEditOpen(true)}>
                <Pencil className="size-4" />
                Edit details
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() => {
                  const action = conn.enabled ? disable : enable;
                  toast.promise(action.mutateAsync(conn.id), {
                    loading: conn.enabled ? "Disabling…" : "Enabling…",
                    success: conn.enabled
                      ? `${conn.display_name} disabled`
                      : `${conn.display_name} enabled`,
                    error: (error: unknown) => errorMessage(error),
                  });
                }}
              >
                {conn.enabled ? (
                  <>
                    <PowerOff className="size-4" />
                    Disable
                  </>
                ) : (
                  <>
                    <DoorOpen className="size-4" />
                    Enable
                  </>
                )}
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem destructive onSelect={() => setDeleteOpen(true)}>
                <Trash2 className="size-4" />
                Delete…
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </div>

      {/* Info card */}
      <Card>
        <CardHeader>
          <CardTitle>Server</CardTitle>
          <CardDescription>
            Endpoint and identity inside the gateway.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <dl className="grid gap-x-8 gap-y-4 text-[13px] sm:grid-cols-2">
            <div className="min-w-0">
              <dt className="text-subtle">Server URL</dt>
              <dd className="mt-1">
                <span className="flex items-start gap-2">
                  <CopyValue value={conn.server_url} className="max-w-full" />
                </span>
              </dd>
            </div>
            <div>
              <dt className="text-subtle">Auth</dt>
              <dd className="mt-1 flex items-center gap-1.5">
                {conn.auth_type === "bearer" ? (
                  <>
                    <KeyRound className="size-3.5 text-subtle" aria-hidden />
                    Bearer token saved
                  </>
                ) : (
                  <>
                    <ShieldOff className="size-3.5 text-subtle" aria-hidden />
                    None
                  </>
                )}
              </dd>
            </div>
            <div>
              <dt className="text-subtle">Gateway slug</dt>
              <dd className="mt-1">
                <CopyValue value={conn.slug} label="Copy slug" />
              </dd>
            </div>
            <div>
              <dt className="text-subtle">Transport</dt>
              <dd className="mt-1 font-mono text-xs">
                {conn.transport_type}
              </dd>
            </div>
            <div>
              <dt className="text-subtle">Last test</dt>
              <dd className="tnum mt-1 flex items-center gap-1.5">
                {conn.last_test_ok === true ? (
                  <CircleCheck className="size-3.5 text-success" aria-hidden />
                ) : conn.last_test_ok === false ? (
                  <CircleX className="size-3.5 text-danger" aria-hidden />
                ) : null}
                {conn.last_test_at ? relativeTime(conn.last_test_at) : "never"}
              </dd>
            </div>
            <div>
              <dt className="text-subtle">Last connected</dt>
              <dd className="tnum mt-1">
                {conn.last_connected_at ? relativeTime(conn.last_connected_at) : "never"}
              </dd>
            </div>
            <div>
              <dt className="text-subtle">Created</dt>
              <dd className="tnum mt-1">{formatDateTime(conn.created_at)}</dd>
            </div>
            <div>
              <dt className="text-subtle">Updated</dt>
              <dd className="tnum mt-1">{formatDateTime(conn.updated_at)}</dd>
            </div>
          </dl>
        </CardContent>
      </Card>

      {/* Capabilities */}
      <Card>
        <CardHeader className="flex-row items-center justify-between">
          <div>
            <CardTitle>Capabilities</CardTitle>
            <CardDescription>
              {snapshot?.tools.length
                ? `Imported ${snapshot.tools.length} tools · captured ${relativeTime(snapshot.captured_at)}`
                : "Nothing imported yet"}
            </CardDescription>
          </div>
          {snapshot?.server_info ? (
            <Badge variant="outline" className="tnum hidden sm:inline-flex">
              <Layers className="size-3" aria-hidden />
              {snapshot.server_info.name} {snapshot.server_info.version} ·{" "}
              {snapshot.server_info.protocol_version}
            </Badge>
          ) : null}
        </CardHeader>
        <CardContent className="pb-5">
          <CapabilitiesPanel
            pending={capabilities.isPending}
            hasSnapshot={Boolean(snapshot)}
            slug={conn.slug}
            snapshot={snapshot ?? null}
            onRefresh={() =>
              toast.promise(refresh.mutateAsync(conn.id), {
                loading: "Refreshing…",
                success: (snap) => `Imported ${snap.tools.length} tools`,
                error: (error: unknown) => errorMessage(error),
              })
            }
            refreshing={refresh.isPending}
          />
        </CardContent>
      </Card>

      {editOpen && (
        <EditDialog
          open={editOpen}
          onOpenChange={setEditOpen}
          connectionId={conn.id}
          initial={{
            display_name: conn.display_name,
            description: conn.description ?? "",
            server_url: conn.server_url,
            auth_type: conn.auth_type,
          }}
          hasCredential={conn.has_credential}
        />
      )}

      <DeleteDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        connectionId={conn.id}
        name={conn.display_name}
        removing={remove.isPending}
      />
    </div>
  );
}

function DetailStatusBadge({
  enabled,
  status,
  lastTestOk,
}: {
  enabled: boolean;
  status: string;
  lastTestOk: boolean | null;
}) {  if (!enabled || status === "disabled") return <Badge variant="muted">Disabled</Badge>;
  if (lastTestOk === false) return <Badge variant="warning">Degraded</Badge>;
  return <Badge variant="success">Active</Badge>;
}

function CapabilitiesPanel({
  pending,
  hasSnapshot,
  slug,
  snapshot,
  onRefresh,
  refreshing,
}: {
  pending: boolean;
  hasSnapshot: boolean;
  slug: string;
  snapshot: CapabilitySnapshot | null;
  onRefresh: () => void;
  refreshing: boolean;
}) {
  if (pending) {
    return (
      <div className="space-y-2" aria-busy>
        <Skeleton className="h-8 w-56 rounded-md" />
        {Array.from({ length: 4 }).map((_, i) => (
          <Skeleton key={i} className="h-12 w-full rounded-md" />
        ))}
      </div>
    );
  }

  if (!hasSnapshot) {
    return (
      <EmptyState
        icon={Wrench}
        title="No capability snapshot"
        description="Nothing is known about this server yet. Refresh capabilities to run the MCP handshake and import its tools."
        action={
          <Button onClick={onRefresh} disabled={refreshing}>
            {refreshing ? <Loader className="animate-spin" /> : <RefreshCw />}
            Refresh capabilities
          </Button>
        }
        hint="Snapshots are refreshed automatically when you test the connection."
      />
    );
  }

  const tools = snapshot?.tools ?? [];
  // The contract defines tools only; resources/prompts are surfaced when the
  // snapshot carries them, defensively mapped rather than inventing fields.
  const extra = snapshot as Record<string, unknown> | null;
  const resources = Array.isArray(extra?.["resources"]) ? (extra?.["resources"] as unknown[]) : [];
  const prompts = Array.isArray(extra?.["prompts"]) ? (extra?.["prompts"] as unknown[]) : [];

  return (
    <Tabs defaultValue="tools">
      <TabsList>
        <TabsTrigger value="tools">Tools ({tools.length})</TabsTrigger>
        <TabsTrigger value="resources">Resources ({resources.length})</TabsTrigger>
        <TabsTrigger value="prompts">Prompts ({prompts.length})</TabsTrigger>
      </TabsList>

      <TabsContent value="tools" className="mt-3">
        {tools.length === 0 ? (
          <p className="py-6 text-center text-[13px] text-subtle">
            The server declared no tools. Refresh capabilities if you expect some.
          </p>
        ) : (
          <ul className="divide-y divide-line rounded-md border border-line">
            {tools.map((tool) => (
              <li
                key={tool.name}
                className="flex flex-wrap items-start gap-x-4 gap-y-1 px-3.5 py-2.5"
              >
                <div className="min-w-0 flex-1">
                  <p className="text-[13px] font-medium">
                    {tool.title ?? tool.name}
                    <span className="ml-2 font-mono text-xs text-subtle">{tool.name}</span>
                  </p>
                  <p className="mt-0.5 text-xs leading-relaxed text-muted">
                    {truncate(tool.description, 110)}
                  </p>
                </div>
                <CopyValue value={`${slug}__${tool.name}`} label="Copy gateway tool name" />
              </li>
            ))}
          </ul>
        )}
      </TabsContent>

      {(["resources", "prompts"] as const).map((kind) => (
        <TabsContent key={kind} value={kind} className="mt-3">
          {kind === "resources" ? (
            resources.length === 0 ? (
              <p className="py-6 text-center text-[13px] text-subtle">
                The server snapshot declares no resources. Resource discovery
                becomes available when the upstream exposes them.
              </p>
            ) : (
              <pre className="overflow-x-auto rounded-md border border-line bg-raised p-3 font-mono text-xs">
                {JSON.stringify(resources, null, 2)}
              </pre>
            )
          ) : prompts.length === 0 ? (
            <p className="py-6 text-center text-[13px] text-subtle">
              The server snapshot declares no prompts. Prompt discovery becomes
              available when the upstream exposes them.
            </p>
          ) : (
            <pre className="overflow-x-auto rounded-md border border-line bg-raised p-3 font-mono text-xs">
              {JSON.stringify(prompts, null, 2)}
            </pre>
          )}
        </TabsContent>
      ))}
    </Tabs>
  );
}

type EditInitial = {
  display_name: string;
  description: string;
  server_url: string;
  auth_type: "none" | "bearer" | "oauth";
};

function EditDialog({
  open,
  onOpenChange,
  connectionId,
  initial,
  hasCredential,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  connectionId: string;
  initial: EditInitial;
  hasCredential: boolean;
}) {
  const { update } = useConnectionMutations(connectionId);
  const [form, setForm] = useState<EditInitial>(initial);
  const [credential, setCredential] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [authType, setAuthType] = useState<"none" | "bearer" | "oauth">(initial.auth_type);

  async function save() {
    if (!form.display_name.trim()) {
      setError("Display name is required");
      return;
    }
    try {
      new URL(form.server_url.trim());
    } catch {
      setError("Enter a valid server URL including https://");
      return;
    }
    await update.mutateAsync({
      display_name: form.display_name.trim(),
      description: form.description.trim() || null,
      server_url: form.server_url.trim(),
      auth_type: authType,
      credential:
        authType === "bearer" && credential.trim() ? credential.trim() : null,
    });
    toast.success("Connection updated");
    onOpenChange(false);
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Edit connection</DialogTitle>
          <DialogDescription>
            Changing the URL keeps stored tools until you refresh capabilities.
          </DialogDescription>
        </DialogHeader>
        <DialogBody>
          <form
            className="grid gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              void save().catch((e: unknown) =>
                setError(e instanceof Error ? e.message : "Update failed"),
              );
            }}
          >
            <div className="grid gap-1.5">
              <Label htmlFor="edit-name">Display name</Label>
              <Input
                id="edit-name"
                value={form.display_name}
                onChange={(e) => setForm({ ...form, display_name: e.target.value })}
                maxLength={100}
              />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="edit-url">Server URL</Label>
              <Input
                id="edit-url"
                value={form.server_url}
                onChange={(e) => setForm({ ...form, server_url: e.target.value })}
                inputMode="url"
                className="font-mono text-[13px]"
              />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="edit-desc">Description (optional)</Label>
              <Textarea
                id="edit-desc"
                value={form.description}
                onChange={(e) => setForm({ ...form, description: e.target.value })}
                rows={2}
                maxLength={500}
              />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="edit-auth">Auth type</Label>
              <Tabs
                value={authType}
                onValueChange={(v) => setAuthType(v as "none" | "bearer" | "oauth")}
              >
                <TabsList className="w-full">
                  <TabsTrigger value="none" className="flex-1">None</TabsTrigger>
                  <TabsTrigger value="bearer" className="flex-1">Bearer</TabsTrigger>
                </TabsList>
              </Tabs>
              {authType === "bearer" ? (
                <Input
                  id="edit-auth"
                  type="password"
                  placeholder={hasCredential ? "•••••••• (saved — leave empty to keep)" : "Bearer token"}
                  value={credential}
                  onChange={(e) => setCredential(e.target.value)}
                  autoComplete="off"
                  className="mt-1"
                />
              ) : null}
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
          <Button onClick={() => void save()} disabled={update.isPending}>
            {update.isPending ? <Loader className="animate-spin" /> : null}
            Save changes
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function DeleteDialog({
  open,
  onOpenChange,
  connectionId,
  name,
  removing,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  connectionId: string;
  name: string;
  removing: boolean;
}) {
  const { remove } = useConnectionMutations();
  const router = useRouter();

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Delete “{name}”?</DialogTitle>
          <DialogDescription>
            Deletes the connection plus its stored credential and capability
            snapshot. Clients calling its tools will receive errors.
          </DialogDescription>
        </DialogHeader>
        <DialogBody>
          <p className="flex items-center gap-2 rounded-md border border-line bg-raised px-3 py-2 text-[13px] text-muted">
            <Trash2 className="size-3.5 shrink-0 text-danger" aria-hidden />
            This action cannot be undone.
          </p>
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button
            variant="destructive-solid"
            disabled={removing}
            onClick={() => {
              void remove
                .mutateAsync(connectionId)
                .then(() => {
                  toast.success("Connection deleted");
                  router.push("/connections");
                })
                .catch((error: unknown) =>
                  toast.error(errorMessage(error)),
                );
            }}
          >
            Delete connection
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
