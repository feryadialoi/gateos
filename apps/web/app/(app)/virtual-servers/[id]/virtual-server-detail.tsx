"use client";

import {
  Activity,
  ArrowLeft,
  CheckCircle2,
  KeyRound,
  Loader2,
  Plus,
  RefreshCw,
  ShieldCheck,
  Trash2,
  TriangleAlert,
  Wrench,
} from "lucide-react";
import Link from "next/link";
import { useParams, useRouter } from "next/navigation";
import { useState } from "react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button, LinkButton } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { CopyButton, CopyValue } from "@/components/ui/copy-button";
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
import { Input, Textarea } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  useEligibleCapabilities,
  useVirtualActivity,
  useVirtualCredentials,
  useVirtualHealth,
  useVirtualMappings,
  useVirtualServer,
  useVirtualServerMutations,
} from "@/lib/queries";
import { errorMessage, formatDateTime, relativeTime, truncate } from "@/lib/format";
import {
  CapabilityPicker,
  selectionKey,
} from "@/components/virtual-servers/capability-picker";
import type {
  EligibleCapability,
  GatewayCredential,
  VirtualCredentialCreated,
  VirtualServer,
  VirtualServerMapping,
} from "@/lib/api/types";

function StatusBadge({ status }: { status: VirtualServer["status"] }) {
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

export function VirtualServerDetail() {
  const params = useParams<{ id: string }>();
  const router = useRouter();
  const id = params?.id ?? "";
  const server = useVirtualServer(id);
  const health = useVirtualHealth(id);
  const mappings = useVirtualMappings(id);
  const credentials = useVirtualCredentials(id);
  const activity = useVirtualActivity(id);
  const mutations = useVirtualServerMutations(id);
  const [deleteOpen, setDeleteOpen] = useState(false);

  if (server.isPending) {
    return (
      <div aria-busy="true" className="space-y-4">
        <Skeleton className="h-5 w-24" />
        <Skeleton className="h-8 w-72" />
        <Skeleton className="h-40 w-full" />
      </div>
    );
  }
  if (server.isError) {
    const notFound = "status" in (server.error as object) &&
      (server.error as { status?: number }).status === 404;
    return notFound ? (
      <EmptyState
        icon={Wrench}
        title="Virtual server not found"
        description="It may have been deleted, or it may belong to another account."
        action={<LinkButton href="/virtual-servers">Back to list</LinkButton>}
      />
    ) : (
      <InlineAlert
        message={errorMessage(server.error)}
        onRetry={() => void server.refetch()}
        retrying={server.isFetching}
      />
    );
  }
  if (!server.data) return null;

  const data = server.data;
  const staleCount =
    mappings.data?.filter((mapping) => Boolean(mapping.stale_reason)).length ?? 0;

  return (
    <div className="space-y-6">
      <div className="space-y-3">
        <Link
          href="/virtual-servers"
          className="inline-flex items-center gap-1.5 text-[13px] text-muted hover:text-fg"
        >
          <ArrowLeft className="size-3.5" aria-hidden />
          Virtual servers
        </Link>
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <h1 className="text-xl font-semibold tracking-tight">{data.name}</h1>
              <StatusBadge status={data.status} />
              {staleCount > 0 ? (
                <Badge variant="warning">{staleCount} need review</Badge>
              ) : null}
            </div>
            <p className="mt-1 text-[13px] text-muted">
              <span className="font-mono">{data.slug}</span>
              {data.description ? ` · ${data.description}` : ""}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {data.status === "active" ? (
              <Button
                variant="secondary"
                onClick={() =>
                  toast.promise(mutations.disable.mutateAsync(id), {
                    loading: "Disabling…",
                    success: "Virtual server disabled",
                    error: (error) => errorMessage(error),
                  })
                }
                disabled={mutations.disable.isPending}
              >
                Disable
              </Button>
            ) : (
              <Button
                onClick={() =>
                  toast.promise(
                    mutations.activate.mutateAsync(id),
                    {
                      loading: "Activating…",
                      success: "Virtual server activated",
                      error: (error) => errorMessage(error),
                    },
                  )
                }
                disabled={mutations.activate.isPending}
              >
                <CheckCircle2 aria-hidden />
                Activate
              </Button>
            )}
            <Button
              variant="destructive"
              onClick={() => setDeleteOpen(true)}
              disabled={mutations.remove.isPending}
            >
              <Trash2 aria-hidden />
              Delete
            </Button>
          </div>
        </div>
      </div>

      <Tabs defaultValue="overview">
        <TabsList className="max-w-full overflow-x-auto">
          <TabsTrigger value="overview">Overview</TabsTrigger>
          <TabsTrigger value="capabilities">
            Capabilities
            <span className="tnum text-subtle">{mappings.data?.length ?? 0}</span>
          </TabsTrigger>
          <TabsTrigger value="access">Access</TabsTrigger>
          <TabsTrigger value="activity">Activity</TabsTrigger>
          <TabsTrigger value="settings">Settings</TabsTrigger>
        </TabsList>

        <TabsContent value="overview" className="pt-4">
          <OverviewTab
            server={data}
            capabilityCount={mappings.data?.length ?? 0}
            enabledCount={
              mappings.data?.filter((mapping) => mapping.enabled).length ?? 0
            }
            staleCount={staleCount}
            credentialCount={credentials.data?.length ?? 0}
            health={health.data}
            healthPending={health.isPending}
          />
        </TabsContent>

        <TabsContent value="capabilities" className="pt-4">
          <CapabilitiesTab
            serverId={id}
            mappings={mappings.data ?? []}
            mappingsPending={mappings.isPending}
            error={mappings.error}
            onRetry={() => void mappings.refetch()}
            mutations={mutations}
          />
        </TabsContent>

        <TabsContent value="access" className="pt-4">
          <AccessTab
            server={data}
            credentials={credentials.data ?? []}
            credentialsPending={credentials.isPending}
            error={credentials.error}
            onRetry={() => void credentials.refetch()}
            mutations={mutations}
          />
        </TabsContent>

        <TabsContent value="activity" className="pt-4">
          <ActivityTab
            events={activity.data ?? []}
            pending={activity.isPending}
            error={activity.error}
            onRetry={() => void activity.refetch()}
          />
        </TabsContent>

        <TabsContent value="settings" className="pt-4">
          <SettingsTab server={data} mutations={mutations} />
        </TabsContent>
      </Tabs>

      <Dialog open={deleteOpen} onOpenChange={setDeleteOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Delete {data.name}?</DialogTitle>
            <DialogDescription>
              Capabilities and scoped credentials are removed immediately. This
              cannot be undone.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDeleteOpen(false)}>
              Cancel
            </Button>
            <Button
              variant="destructive-solid"
              onClick={() => {
                toast.promise(mutations.remove.mutateAsync(id), {
                  loading: "Deleting…",
                  success: () => {
                    router.push("/virtual-servers");
                    return "Virtual server deleted";
                  },
                  error: (error) => errorMessage(error),
                });
                setDeleteOpen(false);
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

/* -------------------------------------------------------------------------- */
/* Overview                                                                   */
/* -------------------------------------------------------------------------- */

function OverviewTab({
  server,
  capabilityCount,
  enabledCount,
  staleCount,
  credentialCount,
  health,
  healthPending,
}: {
  server: VirtualServer;
  capabilityCount: number;
  enabledCount: number;
  staleCount: number;
  credentialCount: number;
  health: ReturnType<typeof useVirtualHealth>["data"];
  healthPending: boolean;
}) {
  return (
    <div className="space-y-4">
      <Card>
        <CardHeader>
          <CardTitle>Endpoint</CardTitle>
        </CardHeader>
        <CardContent className="space-y-3">
          <div className="flex flex-wrap items-center gap-2 text-[13px]">
            <span className="text-subtle">Path</span>
            <CopyValue value={`/mcp/v/${server.endpoint_identifier}`} />
          </div>
          <p className="text-xs leading-relaxed text-subtle">
            Prefix the path with your GateOS server URL. Clients must present a
            credential scoped to this server; plain gateway credentials cannot
            use this endpoint.
          </p>
          <dl className="grid grid-cols-2 gap-3 border-t border-line pt-3 text-[13px] sm:grid-cols-4">
            <div>
              <dt className="text-subtle">Status</dt>
              <dd className="mt-0.5 capitalize">{server.status}</dd>
            </div>
            <div>
              <dt className="text-subtle">Capabilities</dt>
              <dd className="mt-0.5">
                {enabledCount} exposed
                {capabilityCount !== enabledCount
                  ? ` of ${capabilityCount}`
                  : ""}
              </dd>
            </div>
            <div>
              <dt className="text-subtle">Clients</dt>
              <dd className="mt-0.5">{credentialCount}</dd>
            </div>
            <div>
              <dt className="text-subtle">Updated</dt>
              <dd className="mt-0.5">{relativeTime(server.updated_at)}</dd>
            </div>
          </dl>
          {staleCount > 0 ? (
            <p className="flex items-center gap-2 rounded-md border border-warning/30 bg-warning/10 px-3 py-2 text-[13px] text-warning">
              <TriangleAlert className="size-4 shrink-0" aria-hidden />
              {staleCount} capability mapping{staleCount === 1 ? "" : "s"} need
              review before they can be invoked again.
            </p>
          ) : null}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Upstream health</CardTitle>
        </CardHeader>
        <CardContent>
          {healthPending ? (
            <div className="space-y-2" aria-busy="true">
              <Skeleton className="h-9 w-full" />
              <Skeleton className="h-9 w-full" />
            </div>
          ) : !health || health.connections.length === 0 ? (
            <p className="text-[13px] text-muted">
              No upstream connections are referenced yet.
            </p>
          ) : (
            <ul className="divide-y divide-line">
              {health.connections.map((connection) => (
                <li
                  key={connection.connection_id}
                  className="flex flex-wrap items-center justify-between gap-2 py-2.5 text-[13px]"
                >
                  <span className="flex items-center gap-2">
                    <span className="size-1.5 rounded-full bg-current" aria-hidden />
                    {connection.display_name}
                  </span>
                  <span className="flex items-center gap-2">
                    {!connection.enabled ? (
                      <Badge variant="warning">Connection disabled</Badge>
                    ) : connection.last_test_ok === false ? (
                      <Badge variant="warning">Last test failed</Badge>
                    ) : (
                      <Badge variant="success">Connected</Badge>
                    )}
                    <span className="text-xs text-subtle">
                      tested {relativeTime(connection.last_test_at)}
                    </span>
                  </span>
                </li>
              ))}
            </ul>
          )}
          <p className="mt-3 border-t border-line pt-2 text-xs text-subtle">
            Health reflects connection state; open capabilities to review stale
            mappings.
          </p>
        </CardContent>
      </Card>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Capabilities                                                               */
/* -------------------------------------------------------------------------- */

type Mutations = ReturnType<typeof useVirtualServerMutations>;

function CapabilitiesTab({
  serverId,
  mappings,
  mappingsPending,
  error,
  onRetry,
  mutations,
}: {
  serverId: string;
  mappings: VirtualServerMapping[];
  mappingsPending: boolean;
  error: unknown;
  onRetry: () => void;
  mutations: Mutations;
}) {
  const [addOpen, setAddOpen] = useState(false);
  const [reviewTarget, setReviewTarget] =
    useState<VirtualServerMapping | null>(null);
  const [renameTarget, setRenameTarget] =
    useState<VirtualServerMapping | null>(null);
  const [removeTarget, setRemoveTarget] =
    useState<VirtualServerMapping | null>(null);

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-[13px] text-muted">
          Only enabled capabilities are discoverable through this server.
        </p>
        <Button size="sm" onClick={() => setAddOpen(true)}>
          <Plus aria-hidden />
          Add capability
        </Button>
      </div>

      {mappingsPending ? (
        <Card className="space-y-2 p-4" aria-busy="true">
          <Skeleton className="h-9 w-full" />
          <Skeleton className="h-9 w-full" />
        </Card>
      ) : error ? (
        <InlineAlert message={errorMessage(error)} onRetry={onRetry} />
      ) : mappings.length === 0 ? (
        <EmptyState
          icon={Wrench}
          title="No capabilities yet"
          description="Pick tools from your connections to expose through this server."
          action={
            <Button onClick={() => setAddOpen(true)}>
              <Plus aria-hidden />
              Add capability
            </Button>
          }
        />
      ) : (
        <ul className="divide-y divide-line rounded-lg border border-line bg-surface">
          {mappings.map((mapping) => {
            const stale = Boolean(mapping.stale_reason);
            return (
              <li key={mapping.id} className="flex flex-wrap items-start gap-3 px-4 py-3">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-mono text-[13px] text-fg">
                      {mapping.public_name}
                    </span>
                    {!mapping.enabled ? (
                      <Badge variant="muted">Disabled</Badge>
                    ) : stale ? (
                      <Badge variant="warning">
                        {mapping.stale_reason === "schema_changed"
                          ? "Schema changed"
                          : "Missing upstream"}
                      </Badge>
                    ) : (
                      <Badge variant="success">Serving</Badge>
                    )}
                    {mapping.requires_confirmation ? (
                      <Badge variant="info">Requires confirmation</Badge>
                    ) : null}
                    <Badge variant="outline">{mapping.capability_kind}</Badge>
                  </div>
                  <p className="mt-0.5 text-xs text-muted">
                    <span className="font-mono">{mapping.upstream_name}</span>
                    {" · "}
                    {mapping.connection_name ?? "connection"}
                    {mapping.description
                      ? ` · ${truncate(mapping.description, 90)}`
                      : ""}
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-1.5">
                  {stale ? (
                    <Button
                      size="sm"
                      variant="secondary"
                      onClick={() => setReviewTarget(mapping)}
                    >
                      Review schema
                    </Button>
                  ) : null}
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() =>
                      toast.promise(
                        mutations.updateMapping.mutateAsync({
                          mappingId: mapping.id,
                          patch: { enabled: !mapping.enabled },
                        }),
                        {
                          loading: mapping.enabled ? "Disabling…" : "Enabling…",
                          success: mapping.enabled
                            ? "Capability disabled"
                            : "Capability enabled",
                          error: (failure) => errorMessage(failure),
                        },
                      )
                    }
                  >
                    {mapping.enabled ? "Disable" : "Enable"}
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => setRenameTarget(mapping)}
                  >
                    Rename
                  </Button>
                  <Button
                    size="sm"
                    variant="destructive"
                    onClick={() => setRemoveTarget(mapping)}
                  >
                    Remove
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <AddCapabilityDialog
        serverId={serverId}
        open={addOpen}
        existing={mappings}
        onOpenChange={setAddOpen}
        mutations={mutations}
      />

      <ReviewSchemaDialog
        mapping={reviewTarget}
        onClose={() => setReviewTarget(null)}
        mutations={mutations}
      />

      <RenameMappingDialog
        mapping={renameTarget}
        onClose={() => setRenameTarget(null)}
        mutations={mutations}
      />

      <Dialog
        open={removeTarget !== null}
        onOpenChange={(open) => {
          if (!open) setRemoveTarget(null);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Remove {removeTarget?.public_name}?</DialogTitle>
            <DialogDescription>
              The capability leaves discovery immediately and cannot be invoked.
              The upstream connection is not affected.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setRemoveTarget(null)}>
              Cancel
            </Button>
            <Button
              variant="destructive-solid"
              onClick={() => {
                if (!removeTarget) return;
                toast.promise(
                  mutations.removeMapping.mutateAsync(removeTarget.id),
                  {
                    loading: "Removing…",
                    success: "Capability removed",
                    error: (failure) => errorMessage(failure),
                  },
                );
                setRemoveTarget(null);
              }}
            >
              Remove
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function AddCapabilityDialog({
  serverId,
  open,
  existing,
  onOpenChange,
  mutations,
}: {
  serverId: string;
  open: boolean;
  existing: VirtualServerMapping[];
  onOpenChange: (open: boolean) => void;
  mutations: Mutations;
}) {
  const eligible = useEligibleCapabilities(serverId);
  const [picked, setPicked] = useState<EligibleCapability[]>([]);
  const [error, setError] = useState<string | null>(null);

  const already = new Set(
    existing.map((mapping) => selectionKey(mapping.connection_id, mapping.upstream_name)),
  );

  function selectionKeyOf(item: EligibleCapability) {
    return selectionKey(item.connection_id, item.upstream_name);
  }

  function toggle(item: EligibleCapability) {
    setPicked((current) => {
      if (current.some((entry) => selectionKeyOf(entry) === selectionKeyOf(item))) {
        return current.filter(
          (entry) => selectionKeyOf(entry) !== selectionKeyOf(item),
        );
      }
      return [...current, item];
    });
  }

  function reset() {
    setPicked([]);
    setError(null);
  }

  async function addAll() {
    if (picked.length === 0) return;
    setError(null);
    try {
      for (const item of picked) {
        // Omitting public_name lets the server attach its generated
        // namespaced default; renaming is available on the mapping row.
        await mutations.addMapping.mutateAsync({
          connection_id: item.connection_id,
          upstream_name: item.upstream_name,
          public_name: null,
        });
      }
      toast.success(
        picked.length === 1 ? "Capability added" : `${picked.length} capabilities added`,
      );
      reset();
      onOpenChange(false);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) reset();
        onOpenChange(next);
      }}
    >
      <DialogContent className="max-w-2xl">
        <DialogHeader>
          <DialogTitle>Add capabilities</DialogTitle>
          <DialogDescription>
            Choose tools from your enabled connections. Each gets its generated
            public name; you can rename any of them afterwards.
          </DialogDescription>
        </DialogHeader>
        <DialogBody className="space-y-3">
          <CapabilityPicker
            items={eligible.data ?? []}
            isPending={eligible.isPending}
            error={eligible.isError ? eligible.error : undefined}
            excludeKeys={[...already]}
            selectedKeys={picked.map(selectionKeyOf)}
            onToggle={toggle}
            onSelectAll={(itemsInView) =>
              setPicked((current) => {
                const known = new Set(current.map(selectionKeyOf));
                return [
                  ...current,
                  ...itemsInView.filter((item) => !known.has(selectionKeyOf(item))),
                ];
              })
            }
            onClear={() => setPicked([])}
            emptyMessage="No eligible capabilities left. Refresh a connection to discover more."
          />
          {error ? (
            <p role="alert" className="text-[13px] text-danger">
              {error}
            </p>
          ) : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button
            disabled={picked.length === 0 || mutations.addMapping.isPending}
            onClick={() => void addAll()}
          >
            {mutations.addMapping.isPending ? (
              <Loader2 className="animate-spin" aria-hidden />
            ) : null}
            {picked.length === 1 ? "Add capability" : `Add ${picked.length} capabilities`}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function ReviewSchemaDialog({
  mapping,
  onClose,
  mutations,
}: {
  mapping: VirtualServerMapping | null;
  onClose: () => void;
  mutations: Mutations;
}) {
  return (
    <Dialog
      open={mapping !== null}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent className="max-w-2xl">
        <DialogHeader>
          <DialogTitle>Review upstream schema change</DialogTitle>
          <DialogDescription>
            {mapping?.stale_reason === "upstream_missing"
              ? "The upstream capability no longer exists. Remove the mapping or wait for the connection to expose it again."
              : "The input schema changed since you accepted this capability. Review the current schema before accepting it."}
          </DialogDescription>
        </DialogHeader>
        <DialogBody className="space-y-3">
          <dl className="grid gap-2 text-[12px] sm:grid-cols-2">
            <div>
              <dt className="text-subtle">Accepted fingerprint</dt>
              <dd className="font-mono break-all">
                {mapping?.accepted_schema_fingerprint ?? "none"}
              </dd>
            </div>
            <div>
              <dt className="text-subtle">Current fingerprint</dt>
              <dd className="font-mono break-all">
                {mapping?.current_schema_fingerprint ?? "unavailable"}
              </dd>
            </div>
          </dl>
          <div>
            <p className="mb-1 text-[13px] text-muted">Current input schema</p>
            <pre className="max-h-64 overflow-auto rounded-md border border-line bg-raised p-3 font-mono text-[11px] leading-relaxed">
              {JSON.stringify(mapping?.current_input_schema ?? mapping?.current_schema_fingerprint ?? {}, null, 2)}
            </pre>
          </div>
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Leave unavailable
          </Button>
          <Button
            disabled={mapping?.stale_reason === "upstream_missing"}
            onClick={() => {
              if (!mapping) return;
              mutations.updateMapping
                .mutateAsync({
                  mappingId: mapping.id,
                  patch: { accept_schema_change: true },
                })
                .then(() => {
                  toast.success("Schema accepted; capability restored");
                  onClose();
                })
                .catch((failure) => toast.error(errorMessage(failure)));
            }}
          >
            <RefreshCw aria-hidden />
            Accept current schema
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function RenameMappingDialog({
  mapping,
  onClose,
  mutations,
}: {
  mapping: VirtualServerMapping | null;
  onClose: () => void;
  mutations: Mutations;
}) {
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const value = name || mapping?.public_name || "";
  return (
    <Dialog
      open={mapping !== null}
      onOpenChange={(open) => {
        if (!open) {
          setName("");
          setError(null);
          onClose();
        }
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Rename public capability</DialogTitle>
          <DialogDescription>
            Renaming changes what clients discover. Connected clients should
            refresh their tool list.
          </DialogDescription>
        </DialogHeader>
        <DialogBody className="space-y-2">
          <Label htmlFor="rename-mapping">Public name</Label>
          <Input
            id="rename-mapping"
            className="font-mono"
            value={value}
            onChange={(event) => setName(event.target.value)}
          />
          {error ? (
            <p role="alert" className="text-[13px] text-danger">
              {error}
            </p>
          ) : null}
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button
            onClick={() => {
              if (!mapping) return;
              setError(null);
              mutations.updateMapping
                .mutateAsync({
                  mappingId: mapping.id,
                  patch: { public_name: value.trim() },
                })
                .then(() => {
                  toast.success("Public name updated");
                  setName("");
                  onClose();
                })
                .catch((failure) => setError(errorMessage(failure)));
            }}
          >
            Save name
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/* -------------------------------------------------------------------------- */
/* Access                                                                     */
/* -------------------------------------------------------------------------- */

function AccessTab({
  server,
  credentials,
  credentialsPending,
  error,
  onRetry,
  mutations,
}: {
  server: VirtualServer;
  credentials: GatewayCredential[];
  credentialsPending: boolean;
  error: unknown;
  onRetry: () => void;
  mutations: Mutations;
}) {
  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState("MCP client");
  const [created, setCreated] = useState<VirtualCredentialCreated | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [revokeTarget, setRevokeTarget] = useState<GatewayCredential | null>(
    null,
  );

  const snippet = created
    ? JSON.stringify(
        {
          mcpServers: {
            [server.name]: {
              url: created.setup.mcp_url,
              headers: { Authorization: `Bearer ${created.token}` },
            },
          },
        },
        null,
        2,
      )
    : "";

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-[13px] text-muted">
          Each credential authorizes exactly this virtual server. Tokens are
          shown once.
        </p>
        <Button size="sm" onClick={() => setCreateOpen(true)}>
          <KeyRound aria-hidden />
          Create credential
        </Button>
      </div>

      {credentialsPending ? (
        <Card className="p-4" aria-busy="true">
          <Skeleton className="h-9 w-full" />
        </Card>
      ) : error ? (
        <InlineAlert message={errorMessage(error)} onRetry={onRetry} />
      ) : credentials.length === 0 ? (
        <EmptyState
          icon={KeyRound}
          title="No client access yet"
          description="Create a credential so an MCP client can connect to this virtual server only."
          action={
            <Button onClick={() => setCreateOpen(true)}>
              <KeyRound aria-hidden />
              Create credential
            </Button>
          }
        />
      ) : (
        <ul className="divide-y divide-line rounded-lg border border-line bg-surface">
          {credentials.map((credential) => (
            <li
              key={credential.id}
              className="flex flex-wrap items-center justify-between gap-2 px-4 py-3"
            >
              <div>
                <p className="flex items-center gap-2 text-[13px]">
                  {credential.name}
                  {credential.revoked ? (
                    <Badge variant="danger">Revoked</Badge>
                  ) : (
                    <Badge variant="success">Active</Badge>
                  )}
                </p>
                <p className="mt-0.5 text-xs text-subtle">
                  <span className="font-mono">{credential.token_prefix}…</span>
                  {" · "}created {formatDateTime(credential.created_at)}
                  {" · "}last used {relativeTime(credential.last_used_at)}
                </p>
              </div>
              {credential.revoked ? null : (
                <Button
                  size="sm"
                  variant="destructive"
                  onClick={() => setRevokeTarget(credential)}
                >
                  Revoke
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}

      <Dialog
        open={createOpen}
        onOpenChange={(open) => {
          setCreateOpen(open);
          if (!open) {
            setCreated(null);
            setFormError(null);
          }
        }}
      >
        <DialogContent>
          {!created ? (
            <>
              <DialogHeader>
                <DialogTitle>Create client credential</DialogTitle>
                <DialogDescription>
                  The token is scoped to {server.name} and is shown only once.
                </DialogDescription>
              </DialogHeader>
              <DialogBody className="space-y-2">
                <Label htmlFor="access-name">Credential name</Label>
                <Input
                  id="access-name"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  maxLength={100}
                />
                {formError ? (
                  <p role="alert" className="text-[13px] text-danger">
                    {formError}
                  </p>
                ) : null}
              </DialogBody>
              <DialogFooter>
                <Button variant="ghost" onClick={() => setCreateOpen(false)}>
                  Cancel
                </Button>
                <Button
                  onClick={() => {
                    setFormError(null);
                    mutations.createCredential
                      .mutateAsync(name.trim() || "MCP client")
                      .then(setCreated)
                      .catch((failure) => setFormError(errorMessage(failure)));
                  }}
                  disabled={mutations.createCredential.isPending}
                >
                  {mutations.createCredential.isPending ? (
                    <Loader2 className="animate-spin" aria-hidden />
                  ) : null}
                  Create
                </Button>
              </DialogFooter>
            </>
          ) : (
            <>
              <DialogHeader>
                <DialogTitle>Credential created</DialogTitle>
                <DialogDescription>
                  Copy it now. It cannot be recovered.
                </DialogDescription>
              </DialogHeader>
              <DialogBody className="space-y-3" role="status">
                <div className="flex items-start gap-2 rounded-md border border-warning/30 bg-warning/10 px-3 py-2 text-[13px] text-warning">
                  <TriangleAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
                  Store this token in your MCP client configuration only.
                </div>
                <div className="space-y-1">
                  <Label>Token</Label>
                  <p className="flex items-center gap-2 rounded-md border border-line bg-raised px-3 py-2 font-mono text-xs">
                    <span className="min-w-0 truncate">{created.token}</span>
                    <CopyButton value={created.token} label="Copy token" />
                  </p>
                </div>
                <div className="space-y-1">
                  <Label>Client configuration</Label>
                  <div className="relative">
                    <pre className="max-h-56 overflow-auto rounded-md border border-line bg-raised px-3 py-2 pr-10 font-mono text-[11px] leading-relaxed">
                      {snippet}
                    </pre>
                    <div className="absolute right-2 top-2">
                      <CopyButton value={snippet} label="Copy configuration" />
                    </div>
                  </div>
                </div>
              </DialogBody>
              <DialogFooter>
                <Button
                  onClick={() => {
                    setCreateOpen(false);
                    setCreated(null);
                    toast.success("Credential saved for use");
                  }}
                >
                  <ShieldCheck aria-hidden />
                  Done, I stored it safely
                </Button>
              </DialogFooter>
            </>
          )}
        </DialogContent>
      </Dialog>

      <Dialog
        open={revokeTarget !== null}
        onOpenChange={(open) => {
          if (!open) setRevokeTarget(null);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Revoke {revokeTarget?.name}?</DialogTitle>
            <DialogDescription>
              The client loses access on its next request. This cannot be undone.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setRevokeTarget(null)}>
              Cancel
            </Button>
            <Button
              variant="destructive-solid"
              onClick={() => {
                if (!revokeTarget) return;
                toast.promise(
                  mutations.revokeCredential.mutateAsync(revokeTarget.id),
                  {
                    loading: "Revoking…",
                    success: "Credential revoked",
                    error: (failure) => errorMessage(failure),
                  },
                );
                setRevokeTarget(null);
              }}
            >
              Revoke
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Activity                                                                   */
/* -------------------------------------------------------------------------- */

function ActivityTab({
  events,
  pending,
  error,
  onRetry,
}: {
  events: { id: string; action: string; detail?: unknown; created_at: string }[];
  pending: boolean;
  error: unknown;
  onRetry: () => void;
}) {
  if (pending) {
    return (
      <Card className="space-y-2 p-4" aria-busy="true">
        <Skeleton className="h-8 w-full" />
        <Skeleton className="h-8 w-full" />
      </Card>
    );
  }
  if (error) return <InlineAlert message={errorMessage(error)} onRetry={onRetry} />;
  if (events.length === 0) {
    return (
      <EmptyState
        icon={Activity}
        title="No activity yet"
        description="Lifecycle, capability, and access changes for this server appear here."
      />
    );
  }
  return (
    <ul className="divide-y divide-line rounded-lg border border-line bg-surface">
      {events.map((event) => (
        <li key={event.id} className="flex flex-wrap items-baseline gap-2 px-4 py-2.5">
          <span className="font-mono text-[12px] text-fg">{event.action}</span>
          <span className="text-xs text-subtle">
            {formatDateTime(event.created_at)}
          </span>
          <span className="ml-auto max-w-full truncate font-mono text-[11px] text-subtle">
            {event.detail ? JSON.stringify(event.detail) : ""}
          </span>
        </li>
      ))}
    </ul>
  );
}

/* -------------------------------------------------------------------------- */
/* Settings                                                                   */
/* -------------------------------------------------------------------------- */

function SettingsTab({
  server,
  mutations,
}: {
  server: VirtualServer;
  mutations: Mutations;
}) {
  const [name, setName] = useState(server.name);
  const [description, setDescription] = useState(server.description ?? "");
  const [error, setError] = useState<string | null>(null);

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader>
          <CardTitle>Metadata</CardTitle>
        </CardHeader>
        <CardContent className="space-y-3">
          <div className="space-y-1.5">
            <Label htmlFor="settings-name">Name</Label>
            <Input
              id="settings-name"
              value={name}
              onChange={(event) => setName(event.target.value)}
              maxLength={100}
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="settings-description">Description</Label>
            <Textarea
              id="settings-description"
              value={description}
              onChange={(event) => setDescription(event.target.value)}
              maxLength={500}
            />
          </div>
          {error ? (
            <p role="alert" className="text-[13px] text-danger">
              {error}
            </p>
          ) : null}
          <div className="flex justify-end">
            <Button
              disabled={mutations.update.isPending}
              onClick={() => {
                setError(null);
                mutations.update
                  .mutateAsync({
                    version: server.version,
                    name: name.trim(),
                    description: description.trim() || null,
                  })
                  .then(() => toast.success("Settings saved"))
                  .catch((failure) => setError(errorMessage(failure)));
              }}
            >
              Save changes
            </Button>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Danger zone</CardTitle>
        </CardHeader>
        <CardContent className="flex flex-wrap items-center justify-between gap-2">
          <p className="text-[13px] text-muted">
            Deleting removes capabilities, credentials, and client access.
          </p>
          <Button
            variant="destructive"
            onClick={() => {
              toast.promise(mutations.remove.mutateAsync(server.id), {
                loading: "Deleting…",
                success: "Virtual server deleted",
                error: (failure) => errorMessage(failure),
              });
            }}
          >
            <Trash2 aria-hidden />
            Delete virtual server
          </Button>
        </CardContent>
      </Card>
    </div>
  );
}
