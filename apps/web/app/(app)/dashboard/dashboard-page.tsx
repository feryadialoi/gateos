"use client";

import Link from "next/link";
import {
  ArrowRight,
  CircleCheck,
  Cable,
  Circle,
  KeyRound,
  Network,
  Plus,
  ScrollText,
  Wrench,
} from "lucide-react";
import { relativeTime, truncate } from "@/lib/format";
import { errorMessage } from "@/lib/format";
import {
  useActivity,
  useConnections,
  useGatewayCredentials,
  useTools,
} from "@/lib/queries";
import { ButtonLink } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { InlineAlert } from "@/components/ui/inline-alert";
import { PageSpinner } from "@/components/ui/spinner";
import { Skeleton } from "@/components/ui/skeleton";

export function DashboardPage() {
  const connections = useConnections();
  const tools = useTools();
  const credentials = useGatewayCredentials();
  const activity = useActivity({ limit: 50 });

  const connectionsData = connections.data ?? [];
  const activeCredentials = (credentials.data ?? []).filter((c) => !c.revoked);
  const allEvents = activity.data?.pages.flatMap((page) => page.items) ?? [];
  const activityItems = allEvents.slice(0, 5);

  if (connections.isPending) {
    return <PageSpinner label="Loading overview" />;
  }

  if (connections.isError) {
    return (
      <InlineAlert
        message={errorMessage(connections.error)}
        onRetry={() => void connections.refetch()}
        retrying={connections.isRefetching}
      />
    );
  }

  const noConnections = connectionsData.length === 0;

  return (
    <div className="space-y-6">
      <p className="text-[13px] text-muted">
        Everything reachable through your gateway, at a glance.
      </p>

      {noConnections ? <SetupChecklist /> : null}

      {/* Stats */}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <StatCard
          href="/connections"
          icon={Network}
          label="Connections"
          value={connectionsData.length}
          detail={`${connectionsData.filter((c) => c.enabled).length} enabled`}
          loading={connections.isPending}
        />
        <StatCard
          href="/explorer"
          icon={Wrench}
          label="Tools available"
          value={tools.data?.length ?? 0}
          detail="namespaced for clients"
          loading={tools.isPending}
        />
        <StatCard
          href="/gateway"
          icon={KeyRound}
          label="Gateway credentials"
          value={activeCredentials.length}
          detail="active keys"
          loading={credentials.isPending}
        />
        <StatCard
          href="/activity"
          icon={ScrollText}
          label="Recent events"
          value={allEvents.length}
          detail="latest 5 shown below"
          loading={activity.isPending}
        />
      </div>

      <div className="grid gap-6 lg:grid-cols-2">
        {/* Quick actions */}
        <Card>
          <CardHeader>
            <CardTitle>Quick actions</CardTitle>
          </CardHeader>
          <CardContent className="grid gap-2 pb-5">
            <QuickAction
              href="/connections/new"
              icon={Plus}
              title="Add connection"
              description="Point the gateway at a new MCP server."
            />
            <QuickAction
              href="/gateway"
              icon={Cable}
              title="Create gateway credential"
              description="Mint a Bearer key for an MCP client."
            />
          </CardContent>
        </Card>

        {/* Recent activity */}
        <Card>
          <CardHeader className="flex-row items-center justify-between">
            <CardTitle>Recent activity</CardTitle>
            <Link
              href="/activity"
              className="inline-flex items-center gap-1 text-xs text-accent hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
            >
              View all
              <ArrowRight className="size-3" aria-hidden />
            </Link>
          </CardHeader>
          <CardContent className="pb-5">
            {activity.isPending ? (
              <div className="space-y-3">
                {Array.from({ length: 4 }).map((_, i) => (
                  <div key={i} className="flex items-center gap-3">
                    <Skeleton className="size-7 rounded-md" />
                    <div className="flex-1 space-y-1.5">
                      <Skeleton className="h-3 w-40" />
                      <Skeleton className="h-2.5 w-24" />
                    </div>
                  </div>
                ))}
              </div>
            ) : activityItems.length === 0 ? (
              <p className="py-4 text-center text-[13px] text-subtle">
                No activity yet — actions will appear here.
              </p>
            ) : (
              <ul className="space-y-1">
                {activityItems.map((event) => (
                  <li
                    key={event.id}
                    className="flex items-baseline justify-between gap-3 rounded-md px-2 py-1.5 hover:bg-raised/60"
                  >
                    <span className="min-w-0">
                      <span className="font-mono text-xs text-fg">{event.action}</span>
                      <span className="ml-2 text-xs text-subtle">
                        {describeEvent(event)}
                      </span>
                    </span>
                    <time
                      className="tnum shrink-0 text-xs text-subtle"
                      dateTime={event.created_at}
                    >
                      {relativeTime(event.created_at)}
                    </time>
                  </li>
                ))}
              </ul>
            )}
          </CardContent>
        </Card>
      </div>
    </div>
  );
}

function describeEvent(event: {
  action: string;
  resource_type?: string | null;
  detail?: Record<string, unknown>;
}): string {
  const detail = event.detail ?? {};
  const name =
    (detail.connection_name as string | undefined) ??
    (detail.name as string | undefined) ??
    (detail.gateway_tool_name as string | undefined);
  if (name) return truncate(name, 40);
  if (event.resource_type) return event.resource_type;
  return "";
}

function StatCard({
  href,
  icon: Icon,
  label,
  value,
  detail,
  loading,
}: {
  href: string;
  icon: React.ComponentType<{ className?: string }>;
  label: string;
  value?: number;
  detail: string;
  loading?: boolean;
}) {
  return (
    <Link
      href={href}
      className="group rounded-lg border border-line bg-surface px-4 py-3.5 transition-colors hover:border-fg/20 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
    >
      <div className="flex items-center gap-2 text-[13px] text-muted">
        <Icon className="size-3.5 text-subtle" aria-hidden />
        {label}
      </div>
      <div className="mt-2 flex items-baseline gap-2">
        {loading || value === undefined ? (
          <Skeleton className="h-7 w-12" />
        ) : (
          <span className="tnum text-2xl font-semibold tracking-tight">{value}</span>
        )}
        <span className="text-xs text-subtle opacity-0 transition-opacity group-hover:opacity-100">
          {detail}
        </span>
      </div>
    </Link>
  );
}

function QuickAction({
  href,
  icon: Icon,
  title,
  description,
}: {
  href: string;
  icon: React.ComponentType<{ className?: string }>;
  title: string;
  description: string;
}) {
  return (
    <Link
      href={href}
      className="flex items-center gap-3 rounded-md border border-line px-3 py-2.5 transition-colors hover:bg-raised/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
    >
      <div className="flex size-8 shrink-0 items-center justify-center rounded-md bg-accent-soft">
        <Icon className="size-4 text-accent" aria-hidden />
      </div>
      <div className="min-w-0">
        <p className="text-[13px] font-medium">{title}</p>
        <p className="truncate text-xs text-subtle">{description}</p>
      </div>
      <ArrowRight className="ml-auto size-3.5 text-subtle" aria-hidden />
    </Link>
  );
}

function SetupChecklist() {
  return (
    <Card className="border-accent/25">
      <CardHeader>
        <CardTitle>Get started</CardTitle>
      </CardHeader>
      <CardContent className="pb-5">
        <ol className="space-y-2.5">
          <li className="flex items-center gap-2.5 text-[13px]">
            <CircleCheck className="size-4 text-success" aria-hidden />
            <span className="text-muted">
              <strong className="font-medium text-fg">Account created.</strong>{" "}
              You are signed in with your Google account.
            </span>
          </li>
          <li className="flex items-center gap-2.5 text-[13px]">
            <Circle className="size-4 text-subtle" aria-hidden />
            <span className="text-muted">
              <strong className="font-medium text-fg">Add a connection.</strong>{" "}
              Register an MCP server so its tools can be discovered.
            </span>
            <ButtonLink href="/connections/new" size="sm" className="ml-auto">
              Add connection
            </ButtonLink>
          </li>
          <li className="flex items-center gap-2.5 text-[13px]">
            <Circle className="size-4 text-subtle" aria-hidden />
            <span className="text-muted">
              <strong className="font-medium text-fg">Mint a credential.</strong>{" "}
              Give your MCP client a gateway key.
            </span>
            <ButtonLink href="/gateway" variant="secondary" size="sm" className="ml-auto">
              Open gateway
            </ButtonLink>
          </li>
        </ol>
      </CardContent>
    </Card>
  );
}
