"use client";

import { Badge, Button, Chip, Code, EmptyState, ErrorAlert, List, PageHeader, Panel, Skeleton } from "designos";
import { ChevronRight, ScrollText } from "lucide-react";
import { useState } from "react";
import { activityFailed, activityLabel, useActivitySubject } from "@/lib/activity";
import type { AuditEvent } from "@/lib/api/types";
import { errorMessage, formatDateTime, relativeTime } from "@/lib/format";
import { useActivity, useStandalone } from "@/lib/queries";
import { cn } from "@/lib/utils";

export function ActivityPage() {
  const standalone = useStandalone();
  const activity = useActivity({ limit: 25 });
  const subjectOf = useActivitySubject();
  const items = activity.data?.pages.flatMap((page) => page.items) ?? [];

  return (
    <>
      <PageHeader
        title="Activity"
        description={`${standalone ? "Changes" : "Sign-ins, changes"} and tool calls, newest first. Secrets are never recorded.`}
      />

      {activity.isPending ? (
        <div className="grid gap-1.5" aria-busy>
          {Array.from({ length: 8 }, (_, i) => (
            <Skeleton key={i} className="h-12" />
          ))}
        </div>
      ) : activity.isLoadingError ? (
        <ErrorAlert
          title="Could not load activity"
          message={errorMessage(activity.error)}
          onRetry={() => void activity.refetch()}
          retrying={activity.isRefetching}
        />
      ) : items.length === 0 ? (
        <Panel>
          <EmptyState
            icon={ScrollText}
            title="No activity yet"
            description="Once you connect a server or a client, every action is listed here."
          />
        </Panel>
      ) : (
        <Panel>
          <List aria-label="Activity">
            {items.map((event) => (
              <EventRow key={event.id} event={event} subject={subjectOf(event)} />
            ))}
          </List>
          {activity.isFetchNextPageError ? (
            <ErrorAlert
              className="mt-3.5"
              title="Could not load older events"
              message={errorMessage(activity.error)}
              onRetry={() => void activity.fetchNextPage()}
              retrying={activity.isFetchingNextPage}
            />
          ) : (
            <div className="mt-3.5 flex items-center justify-between gap-3">
              <p className="text-[13px] text-subtle">
                {activity.hasNextPage ? `Showing the latest ${items.length} events` : `All ${items.length} events`}
              </p>
              {activity.hasNextPage ? (
                <Button size="sm" disabled={activity.isFetchingNextPage} onClick={() => void activity.fetchNextPage()}>
                  {activity.isFetchingNextPage ? "Loading…" : "Show older"}
                </Button>
              ) : null}
            </div>
          )}
        </Panel>
      )}
    </>
  );
}

function EventRow({ event, subject }: { event: AuditEvent; subject: string | null }) {
  const [open, setOpen] = useState(false);
  const hasDetail = Object.keys(event.detail ?? {}).length > 0;

  return (
    <li>
      <button type="button" className="ds-item" aria-expanded={open} onClick={() => setOpen(!open)}>
        <ChevronRight className={cn("size-4 shrink-0 text-subtle transition-transform", open && "rotate-90")} aria-hidden />
        <span className="ds-item-main ds-item-title">
          {activityLabel(event.action)}
          {subject ? <Chip>{subject}</Chip> : null}
          {activityFailed(event) ? <Badge tone="bad">Failed</Badge> : null}
        </span>
        <time className="ml-auto text-xs text-subtle" dateTime={event.created_at} title={formatDateTime(event.created_at)}>
          {relativeTime(event.created_at)}
        </time>
      </button>
      {open ? (
        <div className="px-3.5 pb-2 pt-2.5">
          <p className="text-[13px] text-muted">
            {formatDateTime(event.created_at)}, recorded as <span className="font-mono text-xs">{event.action}</span>
          </p>
          {hasDetail ? (
            <Code className="mt-2">{JSON.stringify(event.detail, null, 2)}</Code>
          ) : (
            <p className="mt-1 text-[13px] text-subtle">No more details were recorded.</p>
          )}
        </div>
      ) : null}
    </li>
  );
}
