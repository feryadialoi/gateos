"use client";

import {
  ArrowLeft,
  ArrowRight,
  CheckCircle2,
  Layers,
  Loader2,
  TriangleAlert,
} from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useMemo, useState } from "react";
import { toast } from "sonner";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { CopyButton } from "@/components/ui/copy-button";
import { Input, Textarea } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Stepper } from "@/components/ui/stepper";
import { CapabilityPicker, selectionKey } from "@/components/virtual-servers/capability-picker";
import {
  useEligibleCapabilities,
  useVirtualMappings,
  useVirtualServerMutations,
  useVirtualServers,
} from "@/lib/queries";
import { api } from "@/lib/api/client";
import { errorMessage } from "@/lib/format";
import type {
  EligibleCapability,
  VirtualCredentialCreated,
} from "@/lib/api/types";

const STEPS = [
  "Details",
  "Capabilities",
  "Aliases & policies",
  "Review",
  "Client access",
] as const;

type Selection = {
  connectionId: string;
  upstreamName: string;
  defaultPublicName: string;
  connectionName: string;
  connectionSlug: string;
  description: string | null;
  schema: unknown;
};

type Policy = {
  alias: string;
  requiresConfirmation: boolean;
  timeoutMs: string;
};

export function NewVirtualServerWizard() {
  const router = useRouter();
  const [step, setStep] = useState(0);
  const [serverId, setServerId] = useState<string | null>(null);
  const [serverName, setServerName] = useState("");
  const [details, setDetails] = useState({ name: "", description: "", slug: "" });
  const [detailsError, setDetailsError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const [selected, setSelected] = useState<Record<string, Selection>>({});
  const [policies, setPolicies] = useState<Record<string, Policy>>({});

  const [issues, setIssues] = useState<string[]>([]);
  const [policyError, setPolicyError] = useState<string | null>(null);
  const [credentialName, setCredentialName] = useState("MCP client");
  const [created, setCreated] = useState<VirtualCredentialCreated | null>(null);

  const servers = useVirtualServers();
  const { create, validate, activate, addMapping, createCredential } =
    useVirtualServerMutations(serverId ?? undefined);
  const eligible = useEligibleCapabilities(serverId ?? "");
  const existingMappings = useVirtualMappings(serverId ?? "");
  const existingMappingKeys = useMemo(
    () =>
      (existingMappings.data ?? []).map((mapping) =>
        selectionKey(mapping.connection_id, mapping.upstream_name),
      ),
    [existingMappings.data],
  );

  const selectedEntries = Object.entries(selected);

  function toggle(item: EligibleCapability) {
    const key = selectionKey(item.connection_id, item.upstream_name);
    setSelected((current) => {
      if (current[key]) {
        const next = { ...current };
        delete next[key];
        return next;
      }
      return {
        ...current,
        [key]: {
          connectionId: item.connection_id,
          upstreamName: item.upstream_name,
          defaultPublicName: item.public_name_default,
          connectionName: item.connection_name,
          connectionSlug: item.connection_slug,
          description: item.description ?? null,
          schema: item.upstream_schema,
        },
      };
    });
    setPolicies((current) => {
      if (current[key]) return current;
      return {
        ...current,
        [key]: {
          alias: item.public_name_default,
          requiresConfirmation: false,
          timeoutMs: "",
        },
      };
    });
  }

  function ensurePolicies(entries: [string, Selection][]) {
    setPolicies((current) => {
      const next = { ...current };
      for (const [key, selection] of entries) {
        if (!next[key]) {
          next[key] = {
            alias: selection.defaultPublicName,
            requiresConfirmation: false,
            timeoutMs: "",
          };
        }
      }
      return next;
    });
  }

  async function submitDetails() {
    setDetailsError(null);
    const name = details.name.trim();
    if (!name) {
      setDetailsError("Give the virtual server a name.");
      return;
    }
    if (name.length > 100) {
      setDetailsError("Name must be at most 100 characters.");
      return;
    }
    setSaving(true);
    try {
      if (!serverId) {
        const server = await create.mutateAsync({
          name,
          description: details.description.trim() || null,
          slug: details.slug.trim() || null,
        });
        setServerId(server.id);
        setServerName(server.name);
      } else {
        const current = servers.data?.find((row) => row.id === serverId);
        await api.updateVirtualServer(serverId, current?.version ?? 1, {
          name,
          description: details.description.trim() || null,
        });
        setServerName(name);
      }
      setStep(1);
    } catch (error) {
      setDetailsError(errorMessage(error));
    } finally {
      setSaving(false);
    }
  }

  async function submitCapabilities() {
    if (selectedEntries.length === 0) {
      setPolicyError("Select at least one capability.");
      return;
    }
    setPolicyError(null);
    ensurePolicies(selectedEntries);
    setStep(2);
  }

  function validateAliases(): string | null {
    const seen = new Map<string, string>();
    for (const [key, policy] of Object.entries(policies)) {
      if (!selected[key]) continue;
      const alias = policy.alias.trim();
      if (!alias) return "Every capability needs a public name.";
      if (alias.includes("__"))
        return `“${alias}” contains “__”, which is reserved for auto-generated names. Use “_” or “-” instead.`;
      if (seen.has(alias))
        return `“${alias}” is used by two capabilities. Public names must be unique within a server.`;
      seen.set(alias, key);
    }
    return null;
  }

  async function persistPolicies() {
    const error = validateAliases();
    if (error) {
      setPolicyError(error);
      return;
    }
    if (!serverId) return;
    setPolicyError(null);
    setSaving(true);
    try {
      for (const [key, selection] of selectedEntries) {
        const policy = policies[key];
        const timeout = policy.timeoutMs.trim()
          ? Number(policy.timeoutMs)
          : null;
        await addMapping.mutateAsync({
          connection_id: selection.connectionId,
          upstream_name: selection.upstreamName,
          public_name: policy.alias.trim(),
          requires_confirmation: policy.requiresConfirmation,
          timeout_ms: timeout && timeout >= 1000 ? timeout : null,
        });
      }
      setStep(3);
    } catch (failure) {
      setPolicyError(errorMessage(failure));
    } finally {
      setSaving(false);
    }
  }

  async function reviewAndActivate() {
    if (!serverId) return;
    setSaving(true);
    setIssues([]);
    try {
      const validation = await validate.mutateAsync(serverId);
      if (!validation.ok) {
        setIssues(
          validation.issues.map((issue) => {
            const record = issue as { message?: string; code?: string };
            return record.message ?? record.code ?? "Invalid configuration";
          }),
        );
        return;
      }
      await activate.mutateAsync(serverId);
      toast.success("Virtual server activated");
      setStep(4);
    } catch (failure) {
      setIssues([errorMessage(failure)]);
    } finally {
      setSaving(false);
    }
  }

  async function createAccess() {
    if (!serverId) return;
    setSaving(true);
    try {
      const result = await createCredential.mutateAsync(
        credentialName.trim() || "MCP client",
      );
      setCreated(result);
    } catch (failure) {
      setPolicyError(errorMessage(failure));
    } finally {
      setSaving(false);
    }
  }

  const snippet = created
    ? JSON.stringify(
        {
          mcpServers: {
            [serverName || "gateos"]: {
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
    <div className="space-y-6">
      <div className="flex items-center gap-3">
        <Link
          href="/virtual-servers"
          className="inline-flex size-8 items-center justify-center rounded-md border border-line text-muted hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
          aria-label="Back to virtual servers"
        >
          <ArrowLeft className="size-4" aria-hidden />
        </Link>
        <div>
          <h1 className="text-xl font-semibold tracking-tight">
            New virtual server
          </h1>
          <p className="text-[13px] text-muted">
            Curate an endpoint from your own connections. You can leave at any
            time and resume from the draft.
          </p>
        </div>
      </div>

      <Stepper label="Creation steps" steps={STEPS} current={step} onSelect={setStep} />

      {step === 0 ? (
        <Card>
          <CardHeader>
            <CardTitle>Name and purpose</CardTitle>
          </CardHeader>
          <CardContent className="space-y-4">
            <div className="space-y-1.5">
              <Label htmlFor="vs-name">Name</Label>
              <Input
                id="vs-name"
                value={details.name}
                onChange={(event) =>
                  setDetails((current) => ({
                    ...current,
                    name: event.target.value,
                  }))
                }
                placeholder="Engineering"
                maxLength={100}
                autoFocus
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="vs-description">Description</Label>
              <Textarea
                id="vs-description"
                value={details.description}
                onChange={(event) =>
                  setDetails((current) => ({
                    ...current,
                    description: event.target.value,
                  }))
                }
                placeholder="Tools my coding agent may use."
                maxLength={500}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="vs-slug">Slug (optional)</Label>
              <Input
                id="vs-slug"
                value={details.slug}
                onChange={(event) =>
                  setDetails((current) => ({
                    ...current,
                    slug: event.target.value,
                  }))
                }
                placeholder="engineering"
                maxLength={40}
                className="font-mono"
              />
              <p className="text-xs text-subtle">
                Stable identifier for this server. Defaults to the name.
              </p>
            </div>
            {detailsError ? (
              <p role="alert" className="text-[13px] text-danger">
                {detailsError}
              </p>
            ) : null}
            <div className="flex justify-end">
              <Button onClick={() => void submitDetails()} disabled={saving}>
                {saving ? <Loader2 className="animate-spin" aria-hidden /> : null}
                Continue
                <ArrowRight aria-hidden />
              </Button>
            </div>
          </CardContent>
        </Card>
      ) : null}

      {step === 1 && serverId ? (
        <div className="space-y-4">
          <Card>
            <CardHeader className="flex-row items-center justify-between">
              <CardTitle>Select capabilities</CardTitle>
              <Badge variant="muted">{selectedEntries.length} selected</Badge>
            </CardHeader>
            <CardContent className="space-y-3">
              <CapabilityPicker
                items={eligible.data ?? []}
                isPending={eligible.isPending}
                error={eligible.isError ? eligible.error : undefined}
                excludeKeys={existingMappingKeys}
                selectedKeys={selectedEntries.map(([key]) => key)}
                onToggle={toggle}
                onSelectAll={(itemsInView) => {
                  const next = { ...selected };
                  for (const item of itemsInView) {
                    const key = selectionKey(
                      item.connection_id,
                      item.upstream_name,
                    );
                    if (!next[key]) {
                      next[key] = {
                        connectionId: item.connection_id,
                        upstreamName: item.upstream_name,
                        defaultPublicName: item.public_name_default,
                        connectionName: item.connection_name,
                        connectionSlug: item.connection_slug,
                        description: item.description ?? null,
                        schema: item.upstream_schema,
                      };
                    }
                  }
                  setSelected(next);
                  ensurePolicies(Object.entries(next));
                }}
                onClear={() => {
                  setSelected({});
                  setPolicies({});
                }}
              />
              {policyError ? (
                <p role="alert" className="text-[13px] text-danger">
                  {policyError}
                </p>
              ) : null}
              <div className="flex items-center justify-between gap-2 pt-1">
                <Button variant="ghost" onClick={() => setStep(0)}>
                  <ArrowLeft aria-hidden />
                  Back
                </Button>
                <div className="flex items-center gap-2">
                  <Button
                    variant="secondary"
                    onClick={() => router.push("/virtual-servers")}
                  >
                    Save draft and exit
                  </Button>
                  <Button
                    onClick={() => void submitCapabilities()}
                    disabled={selectedEntries.length === 0}
                  >
                    Continue
                    <ArrowRight aria-hidden />
                  </Button>
                </div>
              </div>
            </CardContent>
          </Card>
        </div>
      ) : null}

      {step === 2 ? (
        <Card>
          <CardHeader>
            <CardTitle>Public names and policies</CardTitle>
            <p className="text-[13px] text-muted">
              Public names are what MCP clients see. Keep them stable once a
              client is connected.
            </p>
          </CardHeader>
          <CardContent className="space-y-3">
            <ul className="space-y-2">
              {selectedEntries.map(([key, selection]) => {
                const policy = policies[key] ?? {
                  alias: selection.defaultPublicName,
                  requiresConfirmation: false,
                  timeoutMs: "",
                };
                const duplicate =
                  policy.alias.trim() !== "" &&
                  selectedEntries.some(
                    ([otherKey]) =>
                      otherKey !== key &&
                      (policies[otherKey]?.alias ?? "").trim() ===
                        policy.alias.trim(),
                  );
                return (
                  <li
                    key={key}
                    className="rounded-md border border-line px-3 py-3"
                  >
                    <div className="flex flex-wrap items-baseline justify-between gap-2">
                      <p className="text-[13px] text-fg">
                        <span className="font-mono">{selection.upstreamName}</span>{" "}
                        <span className="text-subtle">
                          from {selection.connectionName}
                        </span>
                      </p>
                      <span className="text-xs text-subtle">
                        default{" "}
                        <span className="font-mono">
                          {selection.defaultPublicName}
                        </span>
                      </span>
                    </div>
                    <div className="mt-2 grid gap-3 sm:grid-cols-[1fr_9rem]">
                      <div className="space-y-1">
                        <Label htmlFor={`alias-${key}`}>Public name</Label>
                        <Input
                          id={`alias-${key}`}
                          value={policy.alias}
                          onChange={(event) =>
                            setPolicies((current) => ({
                              ...current,
                              [key]: {
                                ...policy,
                                alias: event.target.value,
                              },
                            }))
                          }
                          className="font-mono"
                          aria-invalid={duplicate}
                        />
                        <p className="text-xs text-subtle">
                          lowercase letters, digits, <code>_</code> and{" "}
                          <code>-</code>; double underscore{" "}
                          <code>__</code> is reserved for auto-generated names
                        </p>
                        {duplicate ? (
                          <p role="alert" className="text-xs text-danger">
                            Duplicate public name within this server.
                          </p>
                        ) : null}
                      </div>
                      <div className="space-y-1">
                        <Label htmlFor={`timeout-${key}`}>
                          Timeout (ms)
                        </Label>
                        <Input
                          id={`timeout-${key}`}
                          inputMode="numeric"
                          value={policy.timeoutMs}
                          onChange={(event) =>
                            setPolicies((current) => ({
                              ...current,
                              [key]: {
                                ...policy,
                                timeoutMs: event.target.value.replace(
                                  /[^0-9]/g,
                                  "",
                                ),
                              },
                            }))
                          }
                          placeholder="30000"
                        />
                      </div>
                    </div>
                    <label className="mt-2 flex items-center gap-2 text-[13px] text-muted">
                      <input
                        type="checkbox"
                        className="size-4 accent-[var(--accent)]"
                        checked={policy.requiresConfirmation}
                        onChange={(event) =>
                          setPolicies((current) => ({
                            ...current,
                            [key]: {
                              ...policy,
                              requiresConfirmation: event.target.checked,
                            },
                          }))
                        }
                      />
                      Require owner confirmation before invocation
                    </label>
                  </li>
                );
              })}
            </ul>
            {policyError ? (
              <p role="alert" className="text-[13px] text-danger">
                {policyError}
              </p>
            ) : null}
            <div className="flex items-center justify-between gap-2">
              <Button variant="ghost" onClick={() => setStep(1)}>
                <ArrowLeft aria-hidden />
                Back
              </Button>
              <div className="flex gap-2">
                <Button
                  variant="secondary"
                  onClick={() => router.push("/virtual-servers")}
                >
                  Save draft and exit
                </Button>
                <Button onClick={() => void persistPolicies()} disabled={saving}>
                  {saving ? <Loader2 className="animate-spin" aria-hidden /> : null}
                  Save and continue
                  <ArrowRight aria-hidden />
                </Button>
              </div>
            </div>
          </CardContent>
        </Card>
      ) : null}

      {step === 3 ? (
        <Card>
          <CardHeader>
            <CardTitle>Review and activate</CardTitle>
            <p className="text-[13px] text-muted">
              Activation validates ownership, upstream availability, and
              capability names.
            </p>
          </CardHeader>
          <CardContent className="space-y-3">
            <dl className="grid gap-3 rounded-md border border-line px-3 py-3 text-[13px] sm:grid-cols-2">
              <div>
                <dt className="text-subtle">Name</dt>
                <dd className="mt-0.5">{serverName}</dd>
              </div>
              <div>
                <dt className="text-subtle">Capabilities</dt>
                <dd className="mt-0.5">{selectedEntries.length}</dd>
              </div>
              <div>
                <dt className="text-subtle">Connections</dt>
                <dd className="mt-0.5">
                  {new Set(
                    selectedEntries.map(([, item]) => item.connectionName),
                  ).size}
                </dd>
              </div>
              <div>
                <dt className="text-subtle">Confirmation-required</dt>
                <dd className="mt-0.5">
                  {
                    selectedEntries.filter(
                      ([key]) => policies[key]?.requiresConfirmation,
                    ).length
                  }
                </dd>
              </div>
            </dl>
            {issues.length > 0 ? (
              <ul
                role="alert"
                className="space-y-1 rounded-md border border-danger/30 bg-danger-soft px-3 py-2 text-[13px] text-danger"
              >
                {issues.map((issue) => (
                  <li key={issue} className="flex items-start gap-2">
                    <TriangleAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
                    {issue}
                  </li>
                ))}
              </ul>
            ) : null}
            <div className="flex items-center justify-between gap-2">
              <Button variant="ghost" onClick={() => setStep(2)}>
                <ArrowLeft aria-hidden />
                Back
              </Button>
              <Button onClick={() => void reviewAndActivate()} disabled={saving}>
                {saving ? <Loader2 className="animate-spin" aria-hidden /> : null}
                Validate and activate
              </Button>
            </div>
          </CardContent>
        </Card>
      ) : null}

      {step === 4 ? (
        <Card>
          <CardHeader>
            <CardTitle>Client access</CardTitle>
            <p className="text-[13px] text-muted">
              Create a credential scoped to this server. The token is shown once.
            </p>
          </CardHeader>
          <CardContent className="space-y-4">
            {!created ? (
              <>
                <div className="space-y-1.5">
                  <Label htmlFor="credential-name">Credential name</Label>
                  <Input
                    id="credential-name"
                    value={credentialName}
                    onChange={(event) => setCredentialName(event.target.value)}
                    maxLength={100}
                  />
                </div>
                <div className="flex items-center justify-between gap-2">
                  <Button
                    variant="ghost"
                    onClick={() =>
                      router.push(`/virtual-servers/${serverId ?? ""}`)
                    }
                  >
                    Skip for now
                  </Button>
                  <div className="flex items-center gap-2">
                    <Button
                      variant="secondary"
                      onClick={() => void createAccess()}
                      disabled={saving}
                    >
                      {saving ? (
                        <Loader2 className="animate-spin" aria-hidden />
                      ) : null}
                      Create credential
                    </Button>
                    <Button
                      variant="ghost"
                      onClick={() =>
                        router.push(`/virtual-servers/${serverId ?? ""}`)
                      }
                    >
                      Finish
                    </Button>
                  </div>
                </div>
              </>
            ) : (
              <div className="space-y-4" role="status">
                <div className="flex items-start gap-2 rounded-md border border-warning/30 bg-warning/10 px-3 py-2 text-[13px] text-warning">
                  <TriangleAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
                  This token cannot be recovered. Store it now.
                </div>
                <div className="space-y-1.5">
                  <Label>Endpoint</Label>
                  <p className="flex items-center gap-2 rounded-md border border-line bg-raised px-3 py-2 font-mono text-xs">
                    <span className="min-w-0 truncate">{created.setup.mcp_url}</span>
                    <CopyButton value={created.setup.mcp_url} label="Copy endpoint" />
                  </p>
                </div>
                <div className="space-y-1.5">
                  <Label>Token</Label>
                  <p className="flex items-center gap-2 rounded-md border border-line bg-raised px-3 py-2 font-mono text-xs">
                    <span className="min-w-0 truncate">{created.token}</span>
                    <CopyButton value={created.token} label="Copy token" />
                  </p>
                </div>
                <div className="space-y-1.5">
                  <Label>Client configuration</Label>
                  <div className="relative">
                    <pre className="max-h-64 overflow-auto rounded-md border border-line bg-raised px-3 py-2 pr-10 font-mono text-[11px] leading-relaxed">
                      {snippet}
                    </pre>
                    <div className="absolute right-2 top-2">
                      <CopyButton value={snippet} label="Copy configuration" />
                    </div>
                  </div>
                </div>
                <div className="flex justify-end">
                  <Button
                    onClick={() =>
                      router.push(`/virtual-servers/${serverId ?? ""}`)
                    }
                  >
                    <CheckCircle2 aria-hidden />
                    Done, I stored it safely
                  </Button>
                </div>
              </div>
            )}
            {policyError ? (
              <p role="alert" className="text-[13px] text-danger">
                {policyError}
              </p>
            ) : null}
          </CardContent>
        </Card>
      ) : null}

      <p className="flex items-center gap-1.5 text-xs text-subtle">
        <Layers className="size-3.5" aria-hidden />
        Drafts stay in the list until you activate them.
      </p>
    </div>
  );
}
