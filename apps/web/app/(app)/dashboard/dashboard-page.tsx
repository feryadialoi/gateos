"use client";

import {
  AreaChart,
  Badge,
  Button,
  Chip,
  CopyButton,
  ErrorAlert,
  Item,
  List,
  PageHeader,
  Panel,
  Pill,
  Skeleton,
} from "designos";
import { CircleCheck, KeyRound, Plus } from "lucide-react";
import Link from "next/link";
import { ConnectionTile } from "@/components/brand-icon";
import { ConnectionStatus } from "@/components/connection-status";
import { activityFailed, activityLabel, useActivitySubject } from "@/lib/activity";
import { ToolCount } from "@/components/tool-count";
import { activityHistory } from "@/lib/activity-history";
import type { Connection, ToolExposure } from "@/lib/api/types";
import { errorMessage, relativeTime } from "@/lib/format";
import { mcpEndpoint } from "@/lib/mcp-endpoint";
import {
  useActivity,
  useConnections,
  useGatewayCredentials,
  useGatewaySettings,
} from "@/lib/queries";

const SHOWN = 5;

export function DashboardPage() {
  const connections = useConnections();
  const items = connections.data;

  return (
    <>
      <PageHeader
        title="Overview"
        description="Everything reachable through your gateway."
        // Without connections, the setup steps below hold these two actions.
        actions={
          !items?.length ? null : (
            <>
              <Button asChild>
                <Link href="/gateway?create=1">
                  <KeyRound aria-hidden />
                  Create credential
                </Link>
              </Button>
              <Button asChild variant="primary">
                <Link href="/connections/new">
                  <Plus aria-hidden />
                  Add connection
                </Link>
              </Button>
            </>
          )
        }
      />

      <div className="grid gap-3.5 lg:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)]">
        {items?.length === 0 ? (
          <SetupPanel />
        ) : (
          <>
            {items ? (
              <ConnectionsPanel items={items} />
            ) : (
              <Panel title="Connections">
                {connections.isLoadingError ? (
                  <ErrorAlert
                    title="Could not load connections"
                    message={errorMessage(connections.error)}
                    onRetry={() => void connections.refetch()}
                    retrying={connections.isRefetching}
                  />
                ) : (
                  <Rows />
                )}
              </Panel>
            )}
            <HistoryPanel />
          </>
        )}
        <ActivityPanel />
        <EndpointPanel />
      </div>
    </>
  );
}

function SeeAll({ href, label }: { href: string; label: string }) {
  return (
    <Pill asChild>
      <Link href={href} aria-label={label}>
        See all
      </Link>
    </Pill>
  );
}

function Rows() {
  return (
    <div className="grid gap-1.5" aria-busy>
      {Array.from({ length: 3 }, (_, i) => (
        <Skeleton key={i} className="h-12" />
      ))}
    </div>
  );
}

function ConnectionsPanel({ items }: { items: Connection[] }) {
  return (
    <Panel
      title="Connections"
      description={items.length > SHOWN ? `${SHOWN} of ${items.length}` : undefined}
      actions={<SeeAll href="/connections" label="See all connections" />}
    >
      <List>
        {items.slice(0, SHOWN).map((conn) => (
          <Item
            key={conn.id}
            link
            media={<ConnectionTile url={conn.server_url} />}
            title={
              <>
                <Link href={`/connections/${conn.id}`} className="ds-item-link">
                  {conn.display_name}
                </Link>
                <ConnectionStatus connection={conn} />
              </>
            }
            description={conn.server_url}
            end={<ToolCount connection={conn} />}
          />
        ))}
      </List>
    </Panel>
  );
}

/** The most the API gives at once. Both activity panels read this one page. */
const ACTIVITY_PAGE = { limit: 100 };

function HistoryPanel() {
  const activity = useActivity(ACTIVITY_PAGE);
  const page = activity.data?.pages[0];
  const history = page ? activityHistory(page.items, Boolean(page.next_cursor), activity.dataUpdatedAt) : null;

  return (
    <Panel
      title="Activity"
      description={
        history
          ? `${history.total} ${history.total === 1 ? "event" : "events"} in the last ${history.period}, per ${history.per}`
          : undefined
      }
    >
      {activity.isLoadingError ? (
        <ErrorAlert
          title="Could not load activity"
          message={errorMessage(activity.error)}
          onRetry={() => void activity.refetch()}
          retrying={activity.isRefetching}
        />
      ) : !page ? (
        <Skeleton className="h-60" />
      ) : history ? (
        <AreaChart data={history.points} label={`Events per ${history.per}`} unit="events" />
      ) : (
        <p className="py-6 text-center text-[13px] text-muted">
          More than {page.items.length} events in the last hour, too many to draw here. The Activity page lists them all.
        </p>
      )}
    </Panel>
  );
}

function ActivityPanel() {
  const subjectOf = useActivitySubject();
  const activity = useActivity(ACTIVITY_PAGE);
  const events = activity.data?.pages[0]?.items.slice(0, SHOWN) ?? [];

  return (
    <Panel title="Recent activity" actions={<SeeAll href="/activity" label="See all activity" />}>
      {activity.isLoadingError ? (
        <ErrorAlert
          title="Could not load activity"
          message={errorMessage(activity.error)}
          onRetry={() => void activity.refetch()}
          retrying={activity.isRefetching}
        />
      ) : activity.isPending ? (
        <Rows />
      ) : events.length === 0 ? (
        <p className="py-6 text-center text-[13px] text-muted">
          Nothing yet. Sign-ins, changes and tool calls appear here.
        </p>
      ) : (
        <List>
          {events.map((event) => {
            const subject = subjectOf(event);
            return (
              <Item
                key={event.id}
                title={
                  <>
                    {activityLabel(event.action)}
                    {subject ? <Chip>{subject}</Chip> : null}
                    {activityFailed(event) ? <Badge tone="bad">Failed</Badge> : null}
                  </>
                }
                end={
                  <time className="text-xs text-subtle" dateTime={event.created_at}>
                    {relativeTime(event.created_at)}
                  </time>
                }
              />
            );
          })}
        </List>
      )}
    </Panel>
  );
}

const EXPOSURE_LABEL: Record<ToolExposure, string> = {
  full: "Full tool list",
  search: "Tool search",
  code: "Code mode",
};

function EndpointPanel() {
  const credentials = useGatewayCredentials();
  const exposure = useGatewaySettings().data?.tool_exposure;
  const active = (credentials.data ?? []).filter((c) => !c.revoked);

  return (
    <Panel
      title="Gateway endpoint"
      description="Point your MCP client here"
      actions={exposure ? <Badge tone="info">{EXPOSURE_LABEL[exposure]}</Badge> : null}
    >
      <List>
        <Item
          title={<span className="font-mono text-[13px]">{mcpEndpoint()}</span>}
          end={<CopyButton look="text" value={mcpEndpoint()} label="Copy URL" />}
        />
        {active.slice(0, 3).map((cred) => (
          <Item
            key={cred.id}
            title={cred.name}
            description={cred.last_used_at ? `Last used ${relativeTime(cred.last_used_at)}` : "Never used"}
            end={<Chip>{cred.token_prefix}</Chip>}
          />
        ))}
      </List>
      {credentials.isPending ? (
        <Skeleton className="mt-1.5 h-14" />
      ) : credentials.isLoadingError ? (
        <ErrorAlert
          className="mt-1.5"
          title="Could not load credentials"
          message={errorMessage(credentials.error)}
          onRetry={() => void credentials.refetch()}
          retrying={credentials.isRefetching}
        />
      ) : active.length === 0 ? (
        <p className="mt-3 text-[13px] text-muted">
          No active credential yet. A client needs one, or it can sign in with OAuth.
        </p>
      ) : active.length > 3 ? (
        <p className="mt-3 text-[13px] text-muted">
          And {active.length - 3} more on the{" "}
          <Link href="/gateway" className="ds-link">
            Gateway page
          </Link>
          .
        </p>
      ) : null}
    </Panel>
  );
}

function SetupPanel() {
  return (
    <Panel title="Get started" description="Two steps until your client can use tools" className="lg:col-span-2">
      <List>
        <Item
          media={<CircleCheck className="size-5 text-success" aria-hidden />}
          title="Account created"
          description="You are signed in with your Google account."
        />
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
          title="Create a credential"
          description="Give your MCP client a key for the gateway."
          end={
            <Button asChild size="sm">
              <Link href="/gateway?create=1">Create credential</Link>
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
