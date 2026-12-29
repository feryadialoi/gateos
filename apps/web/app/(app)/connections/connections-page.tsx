"use client";

import {
  Alert,
  Button,
  Dialog,
  EmptyState,
  ErrorAlert,
  IconButton,
  Item,
  List,
  Menu,
  MenuItem,
  MenuSeparator,
  PageHeader,
  Panel,
  Segmented,
  Skeleton,
} from "designos";
import { Ellipsis, Network, Pencil, PlugZap, Plus, Power, PowerOff, Trash2 } from "lucide-react";
import Link from "next/link";
import { useSearchParams } from "next/navigation";
import { useState } from "react";
import { toast } from "sonner";
import { ConnectionTile } from "@/components/brand-icon";
import { connectionState, ConnectionStatus, type ConnectionState } from "@/components/connection-status";
import { ToolCount } from "@/components/tool-count";
import type { Connection } from "@/lib/api/types";
import { toastConnectionTest } from "@/lib/connection-test";
import { errorMessage, relativeTime } from "@/lib/format";
import { useConnectionMutations, useConnections } from "@/lib/queries";

type Filter = "all" | ConnectionState;

/** The server sends its raw reason. The common ones get a plain sentence. */
function signInErrorMessage(reason: string): string {
  if (reason.includes("access_denied")) return "You did not approve the access at the provider. Nothing was changed.";
  if (/unknown, expired, or reused/.test(reason)) {
    return "The sign-in took longer than 10 minutes, or its page was used twice.";
  }
  return `Reason: ${reason.slice(0, 300).replace(/[.\s]*$/, ".")}`;
}

export function ConnectionsPage() {
  const connections = useConnections();
  // Set by the redirect after a provider sign-in that failed.
  const signInError = useSearchParams().get("provider_auth_error");
  const [filter, setFilter] = useState<Filter>("all");
  const [pendingDelete, setPendingDelete] = useState<Connection | null>(null);

  const items = connections.data ?? [];
  const count = (state: ConnectionState) => items.filter((c) => connectionState(c) === state).length;
  const shown = filter === "all" ? items : items.filter((c) => connectionState(c) === filter);

  return (
    <>
      <PageHeader
        title="Connections"
        description="MCP servers this gateway can reach. Tools from enabled connections are served to your clients."
        actions={
          <Button asChild variant="primary">
            <Link href="/connections/new">
              <Plus aria-hidden />
              Add connection
            </Link>
          </Button>
        }
      />

      {signInError ? (
        <Alert
          role="alert"
          tone="bad"
          title="The provider sign-in did not finish"
          className="mb-3.5"
          action={
            <Button asChild size="sm">
              <Link href="/connections" replace>
                Close
              </Link>
            </Button>
          }
        >
          {signInErrorMessage(signInError)} Open the connection below to sign in again.
        </Alert>
      ) : null}

      {connections.isPending ? (
        <div className="grid gap-1.5" aria-busy>
          {Array.from({ length: 3 }, (_, i) => (
            <Skeleton key={i} className="h-16" />
          ))}
        </div>
      ) : connections.isLoadingError ? (
        <ErrorAlert
          title="Could not load connections"
          message={errorMessage(connections.error)}
          onRetry={() => void connections.refetch()}
          retrying={connections.isRefetching}
        />
      ) : items.length === 0 ? (
        <Panel>
          <EmptyState
            icon={Network}
            title="No connections yet"
            description="Add an MCP server. GateOS checks it, finds its tools and serves them to your clients."
            action={
              <Button asChild variant="primary">
                <Link href="/connections/new">
                  <Plus aria-hidden />
                  Add connection
                </Link>
              </Button>
            }
          />
        </Panel>
      ) : (
        <>
          <Segmented<Filter>
            label="Filter by state"
            className="mb-3.5"
            value={filter}
            onChange={setFilter}
            options={[
              { value: "all", label: "All", count: items.length },
              { value: "active", label: "Active", count: count("active") },
              { value: "attention", label: "Needs attention", count: count("attention") },
              { value: "disabled", label: "Disabled", count: count("disabled") },
            ]}
          />
          <Panel>
            {shown.length === 0 ? (
              <p className="py-8 text-center text-[13px] text-muted">
                No connection is in this state.
              </p>
            ) : (
              <List>
                {shown.map((conn) => (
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
                    end={
                      <>
                        <span className="hidden text-xs text-subtle lg:inline">
                          {conn.last_test_at ? `Tested ${relativeTime(conn.last_test_at)}` : "Never tested"}
                        </span>
                        <ToolCount connection={conn} />
                        <RowMenu connection={conn} onDelete={() => setPendingDelete(conn)} />
                      </>
                    }
                  />
                ))}
              </List>
            )}
          </Panel>
        </>
      )}

      <DeleteDialog connection={pendingDelete} onClose={() => setPendingDelete(null)} />
    </>
  );
}

function RowMenu({ connection, onDelete }: { connection: Connection; onDelete: () => void }) {
  const { enable, disable, test } = useConnectionMutations();
  const { id, enabled, display_name: name } = connection;

  return (
    <Menu
      trigger={
        <IconButton aria-label={`Actions for ${name}`}>
          <Ellipsis aria-hidden />
        </IconButton>
      }
    >
      <MenuItem onSelect={() => toastConnectionTest(test.mutateAsync(id), name)}>
        <PlugZap aria-hidden />
        Test connection
      </MenuItem>
      <MenuItem
        onSelect={() =>
          toast.promise((enabled ? disable : enable).mutateAsync(id), {
            loading: `${enabled ? "Disabling" : "Enabling"} ${name}…`,
            success: `${name} ${enabled ? "disabled" : "enabled"}`,
            error: errorMessage,
          })
        }
      >
        {enabled ? <PowerOff aria-hidden /> : <Power aria-hidden />}
        {enabled ? "Disable" : "Enable"}
      </MenuItem>
      <MenuItem asChild>
        <Link href={`/connections/${id}`}>
          <Pencil aria-hidden />
          Open and edit
        </Link>
      </MenuItem>
      <MenuSeparator />
      <MenuItem danger onSelect={onDelete}>
        <Trash2 aria-hidden />
        Delete
      </MenuItem>
    </Menu>
  );
}

function DeleteDialog({ connection, onClose }: { connection: Connection | null; onClose: () => void }) {
  const { remove } = useConnectionMutations();

  return (
    <Dialog
      open={connection !== null}
      onOpenChange={(open) => !open && onClose()}
      title={`Delete ${connection?.display_name ?? "connection"}?`}
      description="Its stored credential and tool list are deleted too. Clients that call its tools get errors. This cannot be undone."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="danger-solid"
            disabled={remove.isPending}
            onClick={() => {
              if (!connection) return;
              remove.mutate(connection.id, {
                onSuccess: () => {
                  toast.success(`${connection.display_name} deleted`);
                  onClose();
                },
                onError: (error) => toast.error(errorMessage(error)),
              });
            }}
          >
            {remove.isPending ? "Deleting…" : "Delete connection"}
          </Button>
        </>
      }
    />
  );
}
