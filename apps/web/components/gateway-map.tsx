"use client";

import { AreaChart, Button, CopyButton, ErrorAlert, Skeleton } from "designos";
import { KeyRound, MonitorSmartphone, Plus } from "lucide-react";
import Link from "next/link";
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { ConnectionTile } from "@/components/brand-icon";
import { connectionState, needsProviderSignIn } from "@/components/connection-status";
import { activityFailed } from "@/lib/activity";
import type { ActivityHistory } from "@/lib/activity-history";
import type { Connection, ToolExposure } from "@/lib/api/types";
import { errorMessage, relativeTime } from "@/lib/format";
import { mcpEndpoint } from "@/lib/mcp-endpoint";
import {
  useActivity,
  useConnectedApps,
  useConnections,
  useGatewayCredentials,
  useGatewaySettings,
  useStandalone,
  useTools,
} from "@/lib/queries";
import { cn } from "@/lib/utils";

const MAX_CLIENTS = 5;
const MAX_CONNECTIONS = 7;

const EXPOSURE_LABEL: Record<ToolExposure, string> = {
  full: "Full tool list",
  search: "Tool search",
  code: "Code mode",
};

/** How a line looks: `flow` carries calls (weight 0 to 1), `attention` waits for the user, `idle` is unused. */
type LineKind = "flow" | "attention" | "idle";

/** Clients at the left, the gateway in the middle, connections at the right, joined by lines. */
export function GatewayMap({ history, activity }: { history: ActivityHistory | null; activity: ReturnType<typeof useActivity> }) {
  const map = useRef<HTMLDivElement>(null);
  const lines = useLines(map);
  const standalone = useStandalone();

  return (
    <div
      ref={map}
      className="relative grid items-center gap-8 lg:grid-cols-[200px_minmax(0,410px)_270px] xl:grid-cols-[250px_minmax(0,410px)_350px] lg:justify-between lg:gap-10"
    >
      <svg className="pointer-events-none absolute inset-0 hidden size-full lg:block" aria-hidden>
        {lines.map((line) => (
          <g key={line.id} fill="none">
            {line.link === "flow" ? (
              <>
                <path d={line.path} className="stroke-(--ds-accent)" strokeOpacity={0.35} strokeWidth={2 + line.weight * 11} />
                <path d={line.path} className="gate-flow stroke-(--ds-accent-text)" strokeWidth={2.2} />
              </>
            ) : (
              <path
                d={line.path}
                className={line.link === "attention" ? "stroke-warning" : "stroke-(--ds-line-strong)"}
                strokeWidth={1.5}
                strokeDasharray="4 6"
              />
            )}
          </g>
        ))}
      </svg>
      <div className="order-3 lg:order-1">
        {standalone ? <LocalClients activity={activity} /> : <Clients />}
      </div>
      <div className="order-1 lg:order-2">
        <Hub history={history} activity={activity} />
      </div>
      <div className="order-2 lg:order-3">
        <Connections history={history} />
      </div>
    </div>
  );
}

function Column({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section>
      <h2 className="mb-2.5 text-[13px] text-muted">{title}</h2>
      <div className="grid gap-2">{children}</div>
    </section>
  );
}

function Node({ id, side, link, weight = 0, media, title, detail, end, href }: {
  id: string;
  side: "client" | "connection";
  link: LineKind;
  weight?: number;
  media: ReactNode;
  title: string;
  detail: string;
  end?: ReactNode;
  href: string;
}) {
  return (
    <div
      data-node={id}
      data-side={side}
      data-link={link}
      data-weight={weight}
      className={cn(
        "relative flex min-h-15 items-center gap-3 rounded-xl border border-line bg-surface px-3 py-2 transition-colors hover:bg-raised",
        link === "idle" && side === "connection" && "text-subtle",
      )}
    >
      {media}
      <div className="min-w-0 flex-1">
        <Link href={href} className="ds-item-link wrap-anywhere font-medium">
          {title}
        </Link>
        <p className="text-xs text-muted">{detail}</p>
      </div>
      {end}
    </div>
  );
}

function Loading() {
  return (
    <div className="grid gap-2" aria-busy>
      <Skeleton className="h-15" />
      <Skeleton className="h-15" />
      <Skeleton className="h-15" />
    </div>
  );
}

function Clients() {
  const credentials = useGatewayCredentials();
  const apps = useConnectedApps();
  const failed = credentials.isLoadingError ? credentials : apps.isLoadingError ? apps : null;
  const clients = [
    ...(credentials.data ?? []).filter((c) => !c.revoked).map((c) => ({ id: c.id, name: c.name, used: c.last_used_at, icon: KeyRound })),
    ...(apps.data ?? [])
      .filter((a) => !a.revoked_at)
      .map((a) => ({ id: a.id, name: a.client_name, used: a.last_used_at, icon: MonitorSmartphone })),
  ].sort((a, b) => (b.used ?? "").localeCompare(a.used ?? ""));

  return (
    <Column title="Clients">
      {failed ? (
        <ErrorAlert
          title="Could not load clients"
          message={errorMessage(failed.error)}
          onRetry={() => {
            if (credentials.isLoadingError) void credentials.refetch();
            if (apps.isLoadingError) void apps.refetch();
          }}
        />
      ) : credentials.isPending || apps.isPending ? (
        <Loading />
      ) : (
        <>
          {clients.slice(0, MAX_CLIENTS).map(({ id, name, used, icon: Icon }) => (
            <Node
              key={id}
              id={id}
              side="client"
              link={used ? "flow" : "idle"}
              weight={0.3}
              href="/gateway"
              media={<Icon className="size-4 shrink-0 text-subtle" aria-hidden />}
              title={name}
              detail={used ? `Used ${relativeTime(used)}` : "Never used"}
            />
          ))}
          {clients.length > MAX_CLIENTS ? <More href="/gateway" count={clients.length - MAX_CLIENTS} /> : null}
          <Button asChild>
            <Link href="/gateway?create=1">
              <Plus aria-hidden />
              Connect a client
            </Link>
          </Button>
        </>
      )}
    </Column>
  );
}

/** Without tokens the gateway cannot tell clients apart, so they are one node. */
function LocalClients({ activity }: { activity: ReturnType<typeof useActivity> }) {
  const used = activity.data?.pages[0].items.find((event) => event.action === "gateway.tool_executed")?.created_at;
  return (
    <Column title="Clients">
      {activity.isPending ? (
        <Skeleton className="h-15" />
      ) : (
        <Node
          id="local"
          side="client"
          link={used ? "flow" : "idle"}
          weight={0.3}
          href="/gateway"
          media={<MonitorSmartphone className="size-4 shrink-0 text-subtle" aria-hidden />}
          title="On this computer"
          detail={used ? `Used ${relativeTime(used)}` : "No recent calls"}
        />
      )}
      <Button asChild>
        <Link href="/gateway">
          <Plus aria-hidden />
          Connect a client
        </Link>
      </Button>
    </Column>
  );
}

function More({ href, count }: { href: string; count: number }) {
  return (
    <Link href={href} className="ds-link py-1 text-center text-[13px]">
      {count} more
    </Link>
  );
}

function Hub({ history, activity }: { history: ActivityHistory | null; activity: ReturnType<typeof useActivity> }) {
  const exposure = useGatewaySettings().data?.tool_exposure;
  const failed = history?.events.filter(activityFailed).length ?? 0;

  return (
    <section
      data-hub
      aria-label="Gateway"
      className="relative rounded-2xl border border-(--ds-accent)/60 bg-linear-to-b from-(--ds-hub) to-surface to-75% p-5 shadow-[0_0_90px_rgb(33_82_255/0.2)]"
    >
      <div className="flex items-center justify-between gap-3">
        <h2 className="font-semibold">Gateway</h2>
        {exposure ? <span className="text-[13px] text-muted">{EXPOSURE_LABEL[exposure]}</span> : null}
      </div>
      <div className="my-4 min-h-54">
        {activity.isLoadingError ? (
          <ErrorAlert
            title="Could not load tool calls"
            message={errorMessage(activity.error)}
            onRetry={() => void activity.refetch()}
            retrying={activity.isRefetching}
          />
        ) : activity.isPending ? (
          <Skeleton className="h-54" />
        ) : history ? (
          <>
            <p className="text-[42px] font-semibold leading-none tracking-[-0.04em] tabular-nums">{history.total.toLocaleString()}</p>
            <p className="mb-3 mt-1.5 text-[13px] text-muted">
              {history.total === 1 ? "tool call" : "tool calls"} in the last {history.period}
              {failed ? `, ${failed} failed` : ""}
            </p>
            {history.total ? (
              <div className="h-32 [&_.ds-area]:grid-rows-[minmax(90px,1fr)_auto]">
                <AreaChart data={history.points} label={`Tool calls per ${history.per}`} unit="calls" />
              </div>
            ) : (
              <p className="pt-6 text-[13px] text-muted">Calls appear here as soon as a client uses a tool.</p>
            )}
          </>
        ) : (
          <p className="text-[13px] text-muted">More calls in the last hour than fit in one page. The Activity page lists them all.</p>
        )}
      </div>
      <div className="flex items-center justify-between gap-2 rounded-xl bg-bg py-1.5 pl-3 pr-1.5">
        <span className="wrap-anywhere font-mono text-xs">{mcpEndpoint()}</span>
        <CopyButton look="text" value={mcpEndpoint()} label="Copy URL" />
      </div>
    </section>
  );
}

const ORDER = { attention: 0, active: 1, disabled: 2 };

function Connections({ history }: { history: ActivityHistory | null }) {
  const connections = useConnections();
  const tools = useTools().data;
  const calls = new Map<string, number>();
  for (const { resource_id } of history?.events ?? []) if (resource_id) calls.set(resource_id, (calls.get(resource_id) ?? 0) + 1);
  const most = Math.max(1, ...calls.values());
  const callsOf = (conn: Connection) => calls.get(conn.id) ?? 0;
  const items = [...(connections.data ?? [])].sort(
    (a, b) => ORDER[connectionState(a)] - ORDER[connectionState(b)] || callsOf(b) - callsOf(a),
  );

  return (
    <Column title="Connections">
      {connections.isLoadingError ? (
        <ErrorAlert
          title="Could not load connections"
          message={errorMessage(connections.error)}
          onRetry={() => void connections.refetch()}
        />
      ) : connections.isPending ? (
        <Loading />
      ) : (
        <>
          {items.slice(0, MAX_CONNECTIONS).map((conn) => {
            const state = connectionState(conn);
            const count = callsOf(conn);
            const served = tools?.filter((tool) => tool.connection_id === conn.id).length;
            const signIn = needsProviderSignIn(conn);
            return (
              <Node
                key={conn.id}
                id={conn.id}
                side="connection"
                link={state === "attention" ? "attention" : count ? "flow" : "idle"}
                weight={count / most}
                href={`/connections/${conn.id}`}
                media={<ConnectionTile url={conn.server_url} />}
                title={conn.display_name}
                detail={
                  state === "disabled"
                    ? "Disabled"
                    : state === "attention"
                      ? signIn
                        ? "Sign-in needed"
                        : "Last test failed"
                      : served === undefined
                        ? "Active"
                        : `${served} ${served === 1 ? "tool" : "tools"}`
                }
                end={
                  state === "attention" ? (
                    <Link
                      href={`/connections/${conn.id}`}
                      aria-label={`${signIn ? "Sign in to" : "Fix"} ${conn.display_name}`}
                      className="relative z-1 shrink-0 rounded-lg bg-warning/15 px-3 py-1.5 text-[13px] font-medium text-warning hover:bg-warning/25"
                    >
                      {signIn ? "Sign in" : "Fix"}
                    </Link>
                  ) : count ? (
                    <span className="shrink-0 text-right text-xs text-muted">
                      <strong className="block text-sm font-semibold tabular-nums text-fg">{count}</strong>
                      {count === 1 ? "call" : "calls"}
                    </span>
                  ) : null
                }
              />
            );
          })}
          {items.length > MAX_CONNECTIONS ? <More href="/connections" count={items.length - MAX_CONNECTIONS} /> : null}
        </>
      )}
    </Column>
  );
}

type Line = { id: string; path: string; link: LineKind; weight: number };

/** Measures the nodes and draws a curve from each to the hub, again whenever something changes size. */
function useLines(map: React.RefObject<HTMLDivElement | null>): Line[] {
  const [lines, setLines] = useState<Line[]>([]);

  useLayoutEffect(() => {
    const root = map.current;
    if (!root) return;
    const draw = () => {
      const hub = root.querySelector<HTMLElement>("[data-hub]")?.getBoundingClientRect();
      if (!hub) return;
      const origin = root.getBoundingClientRect();
      const next = (["client", "connection"] as const).flatMap((side) => {
        const nodes = [...root.querySelectorAll<HTMLElement>(`[data-side="${side}"]`)];
        return nodes.map((node, i): Line => {
          const box = node.getBoundingClientRect();
          const nodeY = box.top + box.height / 2 - origin.top;
          const hubY = hub.top - origin.top + hub.height * (nodes.length > 1 ? 0.22 + (0.56 * i) / (nodes.length - 1) : 0.5);
          const [x1, y1, x2, y2] =
            side === "client"
              ? [box.right - origin.left, nodeY, hub.left - origin.left, hubY]
              : [hub.right - origin.left, hubY, box.left - origin.left, nodeY];
          const mid = (x1 + x2) / 2;
          return {
            id: node.dataset.node ?? "",
            path: `M${x1} ${y1} C${mid} ${y1} ${mid} ${y2} ${x2} ${y2}`,
            link: node.dataset.link as LineKind,
            weight: Number(node.dataset.weight),
          };
        });
      });
      setLines((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next));
    };
    draw();
    const resized = new ResizeObserver(draw);
    resized.observe(root);
    // Rows come, go and change state without changing the size of the map.
    const changed = new MutationObserver(draw);
    changed.observe(root, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-link", "data-weight"] });
    return () => {
      resized.disconnect();
      changed.disconnect();
    };
  }, [map]);

  return lines;
}
