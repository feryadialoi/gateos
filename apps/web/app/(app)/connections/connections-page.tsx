"use client";

import Link from "next/link";
import { useState } from "react";
import {
  ArrowRight,
  KeyRound,
  Link2,
  Ellipsis,
  Network,
  Pencil,
  PlugZap,
  PowerOff,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { relativeTime, truncate } from "@/lib/format";
import { useConnections, useConnectionMutations, useTools } from "@/lib/queries";
import { Button, ButtonLink } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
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
import { BrandIcon, brandIconFor } from "@/components/ui/brand-icon";
import { EmptyState } from "@/components/ui/empty-state";
import { InlineAlert } from "@/components/ui/inline-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";

export function ConnectionsPage() {
  const connections = useConnections();
  const tools = useTools();
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);

  if (connections.isPending) {
    return (
      <div className="grid gap-3" aria-busy>
        {Array.from({ length: 3 }).map((_, i) => (
          <Skeleton key={i} className="h-20 w-full rounded-lg" />
        ))}
      </div>
    );
  }

  if (connections.isError) {
    return (
      <InlineAlert
        message={connections.error.message}
        onRetry={() => void connections.refetch()}
        retrying={connections.isRefetching}
      />
    );
  }

  const items = connections.data;
  const toolCounts = new Map<string, number>();
  for (const tool of tools.data ?? []) {
    toolCounts.set(tool.connection_id, (toolCounts.get(tool.connection_id) ?? 0) + 1);
  }

  return (
    <div className="space-y-4">
      <p className="text-[13px] text-muted">
        MCP servers this gateway can reach. Tools from enabled connections are
        namespaced and served to your clients.
      </p>

      {items.length === 0 ? (
        <EmptyState
          icon={Network}
          title="No connections yet"
          description="Connections are upstream MCP servers. Register one so the gateway can discover its tools and expose them to your clients."
          action={
            <ButtonLink href="/connections/new">
              <Plus />
              Add connection
            </ButtonLink>
          }
          hint="The wizard validates the server and imports its capabilities before saving."
        />
      ) : (
        <ul className="grid gap-3">
          {items.map((conn) => (
            <li key={conn.id}>
              <Card
                className={cn(
                  "flex flex-col gap-3 px-4 py-4 transition-colors hover:border-fg/20 sm:flex-row sm:items-center",
                  !conn.enabled && "opacity-70",
                )}
              >
                <Link
                  href={`/connections/${conn.id}`}
                  className="group flex min-w-0 flex-1 items-start gap-3 rounded-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                >
                  <div className="flex size-9 shrink-0 items-center justify-center rounded-md border border-line bg-raised">
                    <ConnectionAvatar url={conn.server_url} />
                  </div>
                  <div className="min-w-0">
                    <p className="flex items-center gap-2 text-sm font-medium">
                      <span className="truncate group-hover:text-accent">
                        {conn.display_name}
                      </span>
                      <StatusBadge conn={conn} />
                    </p>
                    <p className="mt-0.5 truncate text-xs text-subtle">
                      {truncate(conn.server_url, 64)}
                      {conn.auth_type === "bearer" ? (
                        <span className="ml-2 inline-flex items-center gap-0.5">
                          <KeyRound className="size-3" aria-hidden />
                          bearer
                        </span>
                      ) : (
                        <span className="ml-2">no auth</span>
                      )}
                    </p>
                  </div>
                </Link>

                <div className="flex items-center gap-4">
                  <p className="tnum hidden text-right text-xs text-subtle sm:block">
                    {toolCounts.get(conn.id) ?? 0} tools
                    <span aria-hidden className="mx-1.5">
                      ·
                    </span>
                    tested {relativeTime(conn.last_test_at)}
                  </p>
                  <div className="flex items-center gap-1">
                    <ButtonLink href={`/connections/${conn.id}`} variant="secondary" size="sm">
                      Open
                      <ArrowRight />
                    </ButtonLink>
                    <RowMenu
                      connectionId={conn.id}
                      enabled={conn.enabled}
                      displayName={conn.display_name}
                      onRequestDelete={() => setPendingDelete(conn.id)}
                    />
                  </div>
                </div>
              </Card>
            </li>
          ))}
        </ul>
      )}

      <DeleteConfirmDialog
        connectionId={pendingDelete}
        onClose={() => setPendingDelete(null)}
      />
    </div>
  );
}

function ConnectionAvatar({ url }: { url: string }) {
  const brand = brandIconFor(url);
  if (brand) {
    return <BrandIcon icon={brand} className="size-4 text-subtle" aria-hidden />;
  }
  return <Network className="size-4 text-subtle" aria-hidden />;
}

function StatusBadge({
  conn,
}: {
  conn: { status: string; enabled: boolean; last_test_ok?: boolean | null };
}) {
  if (!conn.enabled || conn.status === "disabled") {
    return <Badge variant="muted">Disabled</Badge>;
  }
  if (conn.last_test_ok === false) {
    return <Badge variant="warning">Degraded</Badge>;
  }
  return <Badge variant="success">Active</Badge>;
}

function RowMenu({
  connectionId,
  enabled,
  displayName,
  onRequestDelete,
}: {
  connectionId: string;
  enabled: boolean;
  displayName: string;
  onRequestDelete: () => void;
}) {
  const { enable, disable, test } = useConnectionMutations();

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="icon" aria-label={`Actions for ${displayName}`}>
          <Ellipsis />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent>
        <DropdownMenuItem
          onSelect={() =>
            toast.promise(test.mutateAsync(connectionId), {
              loading: `Testing ${displayName}…`,
              success: (result) =>
                result.ok
                  ? `${displayName} is healthy (${result.latency_ms ?? "?"} ms)`
                  : `Test failed: ${result.error?.message ?? "unknown error"}`,
              error: (error: unknown) =>
                error instanceof Error ? error.message : "Test failed",
            })
          }
        >
          <PlugZap className="size-4" />
          Test connection
        </DropdownMenuItem>

        <DropdownMenuItem
          onSelect={() => {
            const action = enabled ? disable : enable;
            toast.promise(action.mutateAsync(connectionId), {
              loading: `${enabled ? "Disabling" : "Enabling"} ${displayName}…`,
              success: `${displayName} ${enabled ? "disabled" : "enabled"}`,
              error: (error: unknown) =>
                error instanceof Error ? error.message : "Request failed",
            });
          }}
        >
          {enabled ? (
            <>
              <PowerOff className="size-4" />
              Disable
            </>
          ) : (
            <>
              <RefreshCw className="size-4" />
              Enable
            </>
          )}
        </DropdownMenuItem>

        <DropdownMenuItem asChild>
          <Link href={`/connections/${connectionId}`}>
            <Pencil className="size-4" />
            Edit details
          </Link>
        </DropdownMenuItem>

        <DropdownMenuSeparator />
        <DropdownMenuItem destructive onSelect={onRequestDelete}>
          <Trash2 className="size-4" />
          Delete…
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function DeleteConfirmDialog({
  connectionId,
  onClose,
}: {
  connectionId: string | null;
  onClose: () => void;
}) {
  const { remove } = useConnectionMutations();

  return (
    <Dialog open={connectionId !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Delete connection</DialogTitle>
          <DialogDescription>
            This deletes the connection and cascades to its stored credentials and
            capability snapshots. Any gateway clients using its tools will start
            failing.
          </DialogDescription>
        </DialogHeader>
        <DialogBody>
          <p className="flex items-center gap-2 rounded-md border border-line bg-raised px-3 py-2 text-[13px] text-muted">
            <Link2 className="size-3.5 shrink-0 text-subtle" aria-hidden />
            This action cannot be undone.
          </p>
        </DialogBody>
        <DialogFooter>
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="destructive-solid"
            disabled={remove.isPending}
            onClick={() => {
              if (!connectionId) return;
              void remove
                .mutateAsync(connectionId)
                .then(() => {
                  toast.success("Connection deleted");
                  onClose();
                })
                .catch((error: unknown) =>
                  toast.error(
                    error instanceof Error ? error.message : "Delete failed",
                  ),
                );
            }}
          >
            <Trash2 />
            Delete connection
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
