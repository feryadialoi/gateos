"use client";

import { Button, Item, List, Panel, Skeleton } from "designos";
import { CircleCheck, Plus } from "lucide-react";
import Link from "next/link";
import { connectionState } from "@/components/connection-status";
import { GatewayMap } from "@/components/gateway-map";
import { activityFailed } from "@/lib/activity";
import { activityHistory } from "@/lib/activity-history";
import type { AuditEvent } from "@/lib/api/types";
import { formatDateTime, relativeTime } from "@/lib/format";
import { useActivity, useConnections, useStandalone, useTools } from "@/lib/queries";

const LATEST = 8;
const isToolCall = (event: AuditEvent) => event.action === "gateway.tool_executed";

export function DashboardPage() {
  const connections = useConnections();
  // The most the API gives at once. The map and the table both read this one page.
  const activity = useActivity({ limit: 100 });
  const page = activity.data?.pages[0];
  const history = page ? activityHistory(page.items, Boolean(page.next_cursor), activity.dataUpdatedAt, isToolCall) : null;
  const empty = connections.data?.length === 0;

  return (
    <>
      <header className="mb-9 flex flex-wrap items-start justify-between gap-4">
        <Headline />
        {connections.data && !empty ? (
          <Button asChild variant="primary">
            <Link href="/connections/new">
              <Plus aria-hidden />
              Add connection
            </Link>
          </Button>
        ) : null}
      </header>
      {empty ? (
        <SetupPanel />
      ) : (
        <>
          <GatewayMap history={history} activity={activity} />
          <LatestCalls activity={activity} calls={page?.items.filter(isToolCall).slice(0, LATEST) ?? []} />
        </>
      )}
    </>
  );
}

/** Answers the question of this page: does it work, and what needs me? */
function Headline() {
  const connections = useConnections().data;
  const tools = useTools().data;
  const waiting = connections?.filter((conn) => connectionState(conn) === "attention").length ?? 0;
  const known = connections?.length && tools;

  return (
    <h1 className="max-w-[34em] text-[28px] font-semibold leading-tight tracking-[-0.025em] max-md:text-2xl">
      {known ? `Your gateway serves ${tools.length} ${tools.length === 1 ? "tool" : "tools"}.` : "Overview"}
      {known && waiting ? (
        <span className="text-warning"> {waiting === 1 ? "1 connection needs you." : `${waiting} connections need you.`}</span>
      ) : null}
    </h1>
  );
}

function LatestCalls({ activity, calls }: { activity: ReturnType<typeof useActivity>; calls: AuditEvent[] }) {
  const connections = useConnections().data;
  // The map above already shows the error of the same request.
  if (activity.isLoadingError) return null;

  return (
    <section className="mt-12">
      <div className="mb-2 flex items-center justify-between gap-3">
        <h2 className="text-base font-semibold">Latest tool calls</h2>
        <Link href="/activity" className="ds-link text-[13px]">
          All activity
        </Link>
      </div>
      {activity.isPending ? (
        <Skeleton className="h-60" />
      ) : calls.length === 0 ? (
        <p className="border-t border-line py-5 text-[13px] text-muted">
          No tool calls yet. Connect a client, then ask it to use one of your tools.
        </p>
      ) : (
        <table className="w-full text-left text-[13px]">
          <thead className="text-muted">
            <tr className="border-b border-line *:py-2.5 *:pr-3 *:font-normal">
              <th>Tool</th>
              <th className="max-sm:hidden">Connection</th>
              <th>Result</th>
              <th className="pr-0! text-right">When</th>
            </tr>
          </thead>
          <tbody>
            {calls.map((call) => {
              const failed = activityFailed(call);
              const tool = call.detail?.tool ?? call.detail?.public_name;
              return (
                <tr key={call.id} className="border-b border-line *:py-2.5 *:pr-3 hover:bg-surface">
                  <td className="wrap-anywhere font-mono text-xs">{typeof tool === "string" ? tool : "Unknown tool"}</td>
                  <td className="max-sm:hidden">
                    {connections?.find((conn) => conn.id === call.resource_id)?.display_name ?? "Deleted connection"}
                  </td>
                  <td className={failed ? "text-danger" : "text-success"}>{failed ? "Failed" : "Worked"}</td>
                  <td className="whitespace-nowrap pr-0! text-right text-muted">
                    <time dateTime={call.created_at} title={formatDateTime(call.created_at)}>
                      {relativeTime(call.created_at)}
                    </time>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </section>
  );
}

function SetupPanel() {
  const standalone = useStandalone();
  return (
    <Panel title="Get started" description="Two steps until your client can use tools">
      <List>
        {standalone ? null : (
          <Item
            media={<CircleCheck className="size-5 text-success" aria-hidden />}
            title="Account created"
            description="You are signed in with your Google account."
          />
        )}
        <Item
          media={<Step>1</Step>}
          title="Add a connection"
          description="Register an MCP server. GateOS then finds its tools."
          end={
            <Button asChild variant="primary" size="sm">
              <Link href="/connections/new">Add connection</Link>
            </Button>
          }
        />
        <Item
          media={<Step>2</Step>}
          title={standalone ? "Connect a client" : "Create a credential"}
          description={
            standalone ? "Give your MCP client the URL of the gateway." : "Give your MCP client a key for the gateway."
          }
          end={
            <Button asChild size="sm">
              {standalone ? (
                <Link href="/gateway">Show the URL</Link>
              ) : (
                <Link href="/gateway?create=1">Create credential</Link>
              )}
            </Button>
          }
        />
      </List>
    </Panel>
  );
}

function Step({ children }: { children: React.ReactNode }) {
  return (
    <span className="grid size-5 place-items-center rounded-full bg-raised text-xs font-medium" aria-hidden>
      {children}
    </span>
  );
}
