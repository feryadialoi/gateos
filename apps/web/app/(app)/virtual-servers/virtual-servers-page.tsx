"use client";

import { ArrowUpRight, Layers, Plus, TriangleAlert } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button, LinkButton } from "@/components/ui/button";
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
import { EmptyState } from "@/components/ui/empty-state";
import { InlineAlert } from "@/components/ui/inline-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { useVirtualServerMutations, useVirtualServers } from "@/lib/queries";
import { errorMessage, relativeTime } from "@/lib/format";
import type { VirtualServer } from "@/lib/api/types";

type Status = VirtualServer["status"];

function statusBadge(status: Status) {
  switch (status) {
    case "active":
      return <Badge variant="success">Active</Badge>;
    case "disabled":
      return <Badge variant="warning">Disabled</Badge>;
    case "deleting":
      return <Badge variant="danger">Deleting</Badge>;
    default:
      return <Badge variant="muted">Draft</Badge>;
  }
}

function healthLabel(server: VirtualServer): {
  label: string;
  variant: "success" | "warning" | "muted" | "danger";
} {
  if (server.status === "disabled") return { label: "Off", variant: "muted" };
  if (server.status === "draft") return { label: "Not activated", variant: "muted" };
  if (server.status === "deleting") return { label: "Deleting", variant: "danger" };
  if ((server.stale_capability_count ?? 0) > 0)
    return {
      label: `${server.stale_capability_count} need review`,
      variant: "warning",
    };
  if ((server.enabled_capability_count ?? 0) === 0)
    return { label: "No capabilities", variant: "warning" };
  return { label: "Healthy", variant: "success" };
}

export function VirtualServersPage() {
  const servers = useVirtualServers();
  const { remove } = useVirtualServerMutations();
  const [deleteTarget, setDeleteTarget] = useState<VirtualServer | null>(null);

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight">Virtual servers</h1>
          <p className="mt-1 max-w-2xl text-[13px] leading-relaxed text-muted">
            Curated MCP endpoints that expose selected capabilities from your
            connections. Give each client only what it needs.
          </p>
        </div>
        <LinkButton href="/virtual-servers/new" variant="default">
          <Plus aria-hidden />
          New virtual server
        </LinkButton>
      </div>

      {servers.isPending ? (
        <div aria-busy="true" className="space-y-2">
          {[0, 1, 2].map((row) => (
            <Card key={row} className="flex items-center gap-4 px-5 py-4">
              <Skeleton className="h-9 w-9 rounded-md" />
              <div className="flex-1 space-y-2">
                <Skeleton className="h-3.5 w-44" />
                <Skeleton className="h-3 w-64" />
              </div>
              <Skeleton className="h-6 w-20" />
            </Card>
          ))}
        </div>
      ) : servers.isError ? (
        <InlineAlert
          message={errorMessage(servers.error)}
          onRetry={() => void servers.refetch()}
          retrying={servers.isFetching}
        />
      ) : servers.data.length === 0 ? (
        <EmptyState
          icon={Layers}
          title="Create your first virtual server"
          description="Combine tools from GitHub, Notion, Linear, or any custom MCP connection into one endpoint for a specific client or workflow."
          action={
            <LinkButton href="/virtual-servers/new">
              <Plus aria-hidden />
              New virtual server
            </LinkButton>
          }
          hint="You can start as a draft and add capabilities later."
        />
      ) : (
        <ul className="space-y-2">
          {servers.data.map((server) => {
            const health = healthLabel(server);
            return (
              <li key={server.id}>
                <Card className="group flex flex-wrap items-center gap-x-5 gap-y-3 px-5 py-4 transition-colors hover:border-fg/15">
                  <div className="flex min-w-0 flex-1 items-start gap-3">
                    <span className="mt-0.5 flex size-9 shrink-0 items-center justify-center rounded-md border border-line bg-raised">
                      <Layers className="size-4 text-subtle" aria-hidden />
                    </span>
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <Link
                          href={`/virtual-servers/${server.id}`}
                          className="truncate text-sm font-medium hover:text-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                        >
                          {server.name}
                        </Link>
                        {statusBadge(server.status)}
                        <Badge variant={health.variant}>{health.label}</Badge>
                      </div>
                      <p className="mt-0.5 truncate text-xs text-muted">
                        <span className="font-mono">{server.slug}</span>
                        {server.description ? ` · ${server.description}` : ""}
                      </p>
                      <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-subtle">
                        <span>
                          {server.enabled_capability_count ?? 0} exposed
                          {(server.capability_count ?? 0) !==
                          (server.enabled_capability_count ?? 0)
                            ? ` of ${server.capability_count}`
                            : ""}{" "}
                          capabilities
                        </span>
                        <span>{server.credential_count ?? 0} clients</span>
                        <span>Updated {relativeTime(server.updated_at)}</span>
                      </div>
                    </div>
                  </div>
                  <div className="ml-auto flex items-center gap-1.5">
                    <LinkButton
                      href={`/virtual-servers/${server.id}`}
                      variant="secondary"
                      size="sm"
                    >
                      Open
                      <ArrowUpRight aria-hidden />
                    </LinkButton>
                    <Button
                      variant="destructive"
                      size="sm"
                      onClick={() => setDeleteTarget(server)}
                    >
                      Delete
                    </Button>
                  </div>
                </Card>
              </li>
            );
          })}
        </ul>
      )}

      <Dialog
        open={deleteTarget !== null}
        onOpenChange={(open) => {
          if (!open) setDeleteTarget(null);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Delete {deleteTarget?.name}?</DialogTitle>
            <DialogDescription>
              Its capabilities, scoped credentials, and client access are removed
              immediately. This cannot be undone.
            </DialogDescription>
          </DialogHeader>
          <DialogBody>
            <div className="flex items-start gap-2 rounded-md border border-danger/30 bg-danger-soft px-3 py-2 text-[13px] text-danger">
              <TriangleAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
              <span>Connected MCP clients will receive authorization errors.</span>
            </div>
          </DialogBody>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDeleteTarget(null)}>
              Cancel
            </Button>
            <Button
              variant="destructive-solid"
              disabled={remove.isPending}
              onClick={() => {
                if (!deleteTarget) return;
                toast.promise(remove.mutateAsync(deleteTarget.id), {
                  loading: "Deleting virtual server…",
                  success: "Virtual server deleted",
                  error: (error) => errorMessage(error),
                });
                setDeleteTarget(null);
              }}
            >
              Delete server
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
