"use client";

import { useState } from "react";
import { ChevronRight, ScrollText } from "lucide-react";
import { formatDateTime, relativeTime, truncate } from "@/lib/format";
import { useActivity } from "@/lib/queries";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { EmptyState } from "@/components/ui/empty-state";
import { InlineAlert } from "@/components/ui/inline-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { cn } from "@/lib/utils";

/** Action strings are free-form per contract; tone is inferred from the verb. */
function toneFor(action: string): "success" | "warning" | "danger" | "info" | "default" {
  if (action.includes("deleted") || action.includes("revoked")) return "danger";
  if (action.includes("disabled")) return "warning";
  if (action.includes("created") || action.includes("enabled")) return "success";
  if (action.includes("refreshed") || action.includes("tested")) return "info";
  return "default";
}

export function ActivityPage() {
  const activity = useActivity({ limit: 25 });
  const [openId, setOpenId] = useState<string | null>(null);

  if (activity.isError) {
    return (
      <InlineAlert
        message={activity.error.message}
        onRetry={() => void activity.refetch()}
        retrying={activity.isRefetching}
      />
    );
  }

  if (activity.isPending) {
    return (
      <Card className="overflow-hidden" aria-busy>
        <Header />
        <div className="divide-y divide-line">
          {Array.from({ length: 8 }).map((_, i) => (
            <div key={i} className="flex items-center gap-4 px-4 py-2.5">
              <Skeleton className="h-3 w-36" />
              <Skeleton className="h-3 flex-1" />
              <Skeleton className="h-3 w-16" />
            </div>
          ))}
        </div>
      </Card>
    );
  }

  const items = activity.data?.pages.flatMap((page) => page.items) ?? [];

  if (items.length === 0) {
    return (
      <EmptyState
        icon={ScrollText}
        title="No activity yet"
        description="The audit log records logins, connection changes, capability refreshes, and credential lifecycle events — newest first."
        hint="Once you connect a server, every action shows up here."
      />
    );
  }

  return (
    <Card className="overflow-hidden">
      <Header />
      <ul className="divide-y divide-line" role="table" aria-label="Audit events">
        {items.map((event) => (
          <li key={event.id}>
            <button
              type="button"
              onClick={() => setOpenId(openId === event.id ? null : event.id)}
              aria-expanded={openId === event.id}
              className="flex w-full items-center gap-3 px-4 py-2.5 text-left transition hover:bg-raised/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent"
            >
              <ChevronRight
                className={cn(
                  "size-3.5 shrink-0 text-subtle transition-transform",
                  openId === event.id && "rotate-90",
                )}
                aria-hidden
              />
              <span className="flex min-w-0 flex-1 flex-wrap items-baseline gap-x-3">
                <Badge variant={toneFor(event.action)} className="font-mono">
                  {event.action}
                </Badge>
                <span className="min-w-0 truncate text-xs text-muted">
                  {eventSummary(event)}
                </span>
              </span>
              <time
                className="tnum shrink-0 text-xs text-subtle"
                dateTime={event.created_at}
                title={formatDateTime(event.created_at)}
              >
                {relativeTime(event.created_at)}
              </time>
            </button>
            {openId === event.id ? (
              <div className="border-t border-line bg-raised/40 px-10 py-3">
                <p className="tnum text-xs text-subtle">
                  {formatDateTime(event.created_at)}
                  {event.resource_type ? ` · ${event.resource_type}` : ""}
                </p>
                {event.detail && Object.keys(event.detail ?? {}).length > 0 ? (
                  <pre className="mt-2 overflow-x-auto font-mono text-xs leading-relaxed text-fg">
                    {JSON.stringify(event.detail, null, 2)}
                  </pre>
                ) : (
                  <p className="mt-1 text-xs text-subtle">No details recorded.</p>
                )}
              </div>
            ) : null}
          </li>
        ))}
      </ul>

      <div className="flex items-center justify-between gap-3 border-t border-line px-4 py-3">
        <span className="tnum text-xs text-subtle">
          {items.length} events
        </span>
        {activity.hasNextPage ? (
          <Button
            variant="secondary"
            size="sm"
            disabled={activity.isFetchingNextPage}
            onClick={() => void activity.fetchNextPage()}
          >
            {activity.isFetchingNextPage ? (
              "Loading…"
            ) : (
              <>
                Load more
                <ChevronRight />
              </>
            )}
          </Button>
        ) : (
          <span className="text-xs text-subtle">End of log</span>
        )}
      </div>
    </Card>
  );
}

function Header() {
  return (
    <div className="flex items-center justify-between px-4 py-3">
      <h2 className="text-[13px] font-semibold text-subtle">Audit log</h2>
      <p className="text-xs text-subtle">newest first · secrets are never logged</p>
    </div>
  );
}

function eventSummary(event: { action: string; resource_type?: string | null; detail?: object }): string {
  const detail = (event.detail ?? {}) as Record<string, unknown>;
  const primary = (detail.connection_name as string | undefined) ?? (detail.name as string | undefined);
  const extras: string[] = [];
  const tool = detail.gateway_tool_name as string | undefined;
  if (tool) extras.push(tool);
  if (typeof detail.ok === "boolean") extras.push(detail.ok ? "ok" : "failed");
  const toolsCount = detail.tools;
  if (typeof toolsCount === "number") extras.push(`${toolsCount} tools`);
  const method = detail.method as string | undefined;
  if (method) extras.push(method);

  const parts = [
    event.resource_type ?? "",
    primary ?? "",
    ...extras,
  ].filter(Boolean);
  const text = parts.join(" · ");
  return truncate(text || "—", 60);
}
