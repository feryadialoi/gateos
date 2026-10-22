"use client";

import React, { useState } from "react";
import { useRouter } from "next/navigation";
import { z } from "zod";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  CircleCheck,
  CircleX,
  GitBranch,
  Loader,
  NotebookText,
  PlugZap,
  ShieldOff,
  KeyRound,
  ListChecks,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api/client";
import type { TestResult } from "@/lib/api/types";
import { useConnectionMutations } from "@/lib/queries";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Input, Textarea } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Stepper } from "@/components/ui/stepper";
import { cn } from "@/lib/utils";

const templates = [
  {
    id: "notion",
    name: "Notion",
    icon: NotebookText,
    server_url: "https://mcp.notion.com/mcp",
    auth_type: "oauth" as const,
    hint: "Official Notion MCP server. Authorizes through the Notion OAuth consent flow after the connection is created.",
  },
  {
    id: "github",
    name: "GitHub",
    icon: GitBranch,
    server_url: "https://api.githubcopilot.com/mcp/",
    auth_type: "bearer" as const,
    hint: "GitHub's MCP endpoint requires a Personal Access Token (classic or fine-grained).",
  },
  {
    id: "jev",
    name: "Jev (TypeSafe)",
    icon: ListChecks,
    server_url: "builtin://jev",
    auth_type: "bearer" as const,
    hint: "Classification tools (jev) served by GateOS itself, powered by your TypeSafe API key. Mint a dedicated key for this connection.",
  },
  {
    id: "custom",
    name: "Custom",
    icon: PlugZap,
    server_url: "",
    auth_type: undefined,
    hint: "Any MCP server speaking streamable HTTP. Paste its endpoint URL in the next step.",
  },
] as const;

type TemplateId = (typeof templates)[number]["id"];

const railBase = ["Template", "Details", "Authentication", "Validate", "Review"] as const;

type Form = {
  template: TemplateId;
  display_name: string;
  description: string;
  server_url: string;
  auth_type: "none" | "bearer" | "oauth";
  credential: string;
};

const INITIAL_FORM: Form = {
  template: "custom",
  display_name: "",
  description: "",
  server_url: "",
  auth_type: "none",
  credential: "",
};

const detailsSchema = z.object({
  display_name: z
    .string()
    .trim()
    .min(1, "Display name is required")
    .max(100, "Keep the name under 100 characters"),
  description: z.string().max(500, "Keep the description under 500 characters"),
  server_url: z.string().trim().url("Enter a valid URL including https://"),
});

export function NewConnectionWizard() {
  const router = useRouter();
  const { create } = useConnectionMutations();
  const [step, setStep] = useState(0);
  const [form, setForm] = useState<Form>({
    template: "custom",
    display_name: "",
    description: "",
    server_url: "",
    auth_type: "none",
    credential: "",
  });
  const [stepError, setStepError] = useState<string | null>(null);
  const [testResult, setTestResult] = useState<TestResult | null>(null);
  const [validating, setValidating] = useState(false);

  const isOauth = form.auth_type === "oauth";
  // For OAuth connections the pre-consent recheck is meaningless: the provider
  // only speaks MCP after the user consents. Slot 3 becomes "Authorize".
  const railSteps = isOauth
    ? (["Template", "Details", "Authentication", "Authorize", "Review"] as const)
    : railBase;

  const patch = (partial: Partial<Form>) => {
    setForm((prev) => ({ ...prev, ...partial }));
    setStepError(null);
  };

  // Secrets and progress never survive the wizard: success, re-entry, or
  // landing back at step 1 all land on a pristine form. The credential in
  // particular must not outlive the submit that consumed it.
  function resetWizard() {
    setForm({ ...INITIAL_FORM });
    setStepError(null);
    setTestResult(null);
    setStep(0);
    validatedFor.current = null;
  }

  function pickTemplate(templateId: TemplateId) {
    const template = templates.find((t) => t.id === templateId);
    if (!template) return;
    const applied: Partial<Form> = { template: templateId };
    // Presets fill the URL + auth hints but stay editable in Details.
    if (template.server_url) applied.server_url = template.server_url;
    if (!template.server_url) {
      applied.server_url = "";
      applied.display_name = "";
    }
    if (template.auth_type) applied.auth_type = template.auth_type;
    patch(applied);
    setStep(1);
  }

  function submitDetails() {
    const parsed = detailsSchema.safeParse(form);
    if (!parsed.success) {
      setStepError(parsed.error.issues[0]?.message ?? "Check the fields above");
      return;
    }
    // Suggest a display name from the URL when the user left it empty. A
    // builtin:// URL has no public host, so use its server name.
    if (!form.display_name.trim()) {
      try {
        if (form.server_url.trim().startsWith("builtin://")) {
          const server = form.server_url.trim().replace(/^builtin:\/\//, "");
          patch({ display_name: server.replace(/(^|[-_])(\w)/g, (m) => m.toUpperCase()) });
        } else {
          const host = new URL(form.server_url).hostname.replace(/^www\./, "");
          patch({ display_name: host.split(".")[0].replace(/(^|[-_])(\w)/g, (m) => m.toUpperCase()) });
        }
      } catch {
        setStepError("Enter a valid URL including https://");
        return;
      }
    }
    setStep(2);
  }

  function submitAuth() {
    if (form.auth_type === "bearer" && form.credential.trim().length < 8) {
      setStepError("Enter the bearer token (at least a few characters).");
      return;
    }
    if (form.auth_type === "oauth") {
      // Authorization happens with the provider right after creation.
      setTestResult(null);
    }
    setStep(3);
    // Validation (non-OAuth) auto-runs when the Validate step mounts.
  }

  // Validate auto-runs whenever the step is entered without a fresh result —
  // including re-entry after going Back, and after changing the token or URL
  // (the guard key includes both). A passing result is kept: returning shows
  // the last good handshake without re-running.
  const validatedFor = React.useRef<string | null>(null);
  const validationKey = `${form.server_url}|${form.credential}`;
  React.useEffect(() => {
    if (step !== 3 || isOauth) return;
    if (validatedFor.current === validationKey) return;
    validatedFor.current = validationKey;
    void runValidation();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step, isOauth]);

  async function runValidation() {
    setValidating(true);
    setTestResult(null);
    try {
      const result = await api.validateConnection({
        display_name: form.display_name.trim() || "Untitled connection",
        description: form.description.trim() || null,
        server_url: form.server_url.trim(),
        auth_type: form.auth_type,
        credential: form.auth_type === "bearer" ? form.credential.trim() : null,
      });
      setTestResult(result);
    } catch (error) {
      setTestResult({
        ok: false,
        latency_ms: null,
        server_info: null,
        error: {
          code: "network_error",
          message:
            error instanceof ApiError
              ? error.message
              : "Could not reach the gateway to validate. Try again.",
        },
        checked_at: new Date().toISOString(),
      });
    } finally {
      setValidating(false);
    }
  }

  async function startOauth(connectionId: string) {
    try {
      const started = await api.startAuthorization(connectionId);
      window.location.href = started.authorization_url;
      return started.authorization_url;
    } catch (error) {
      toast.error(
        error instanceof ApiError ? error.message : "Could not start provider authorization.",
      );
      router.push(`/connections/${connectionId}`);
      return null;
    }
  }

  function submitCreate() {
    toast.promise(
      create.mutateAsync({
        display_name: form.display_name.trim(),
        description: form.description.trim() || null,
        server_url: form.server_url.trim(),
        auth_type: form.auth_type,
        credential: form.auth_type === "bearer" ? form.credential.trim() : null,
      }),
      {
        loading: "Creating connection…",
        success: async (connection) => {
          // The form never survives a successful submit: clear it before any
          // navigation so the wizard cannot show stale data afterwards.
          resetWizard();
          if (form.auth_type === "oauth") {
            await startOauth(connection.id);
            return "Opening provider sign-in…";
          }
          router.push(`/connections/${connection.id}`);
          return `${connection.display_name} connected`;
        },
        error: (error: unknown) =>
          error instanceof Error ? error.message : "Create failed",
      },
    );
  }

  function advance() {
    switch (step) {
      case 0:
        return;
      case 1:
        return submitDetails();
      case 2:
        return submitAuth();
      case 3:
        if (form.auth_type === "oauth") return setStep(4);
        if (testResult?.ok) return setStep(4);
        return void runValidation();
      case 4:
        return submitCreate();
    }
  }

  function back() {
    setStepError(null);
    setStep((s) => Math.max(0, s - 1));
  }

  const hasNext = step > 0;
  const nextLabel =
    step === 1 ? "Next" : step === 2 ? "Next" : step === 3 && isOauth ? "Continue" : "Create connection";

  // Placeholder mirrors the chosen template so the example never drifts from
  // what the user is actually connecting.
  const displayNamePlaceholder =
    form.template === "notion"
      ? "e.g. Notion (workspace)"
      : form.template === "github"
        ? "e.g. GitHub (org)"
        : form.template === "jev"
          ? "e.g. Jev (TypeSafe)"
          : "e.g. Prod MCP server";

  return (
    <Card className="overflow-hidden">
      {/* progress */}
      <Stepper label="Connection steps" steps={railSteps} current={step} onSelect={setStep} />

      <CardContent className="pb-6 pt-5">
        {step === 0 ? (
          <StepShell
            title="Pick a starting point"
            description="Presets fill in the endpoint and auth hints — everything stays editable."
          >
            <div className="grid gap-2 sm:grid-cols-3">
              {templates.map((template) => (
                <button
                  key={template.id}
                  type="button"
                  onClick={() => pickTemplate(template.id)}
                  className="flex flex-col items-start gap-2 rounded-md border border-line bg-raised px-3.5 py-3 text-left transition hover:border-accent/50 hover:bg-raised/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
                >
                  <template.icon className="size-4 text-subtle" aria-hidden />
                  <span className="text-sm font-medium">{template.name}</span>
                  <span className="text-xs leading-relaxed text-subtle">
                    {template.hint}
                  </span>
                </button>
              ))}
            </div>
          </StepShell>
        ) : null}

        {step === 1 ? (
          <StepShell
            title="Connection details"
            description="How the connection appears in the gateway and where it points."
          >
            <form
              className="grid gap-4"
              onSubmit={(event) => {
                event.preventDefault();
                submitDetails();
              }}
             
            >
              <div className="grid gap-1.5">
                <Label htmlFor="display_name">Display name</Label>
                <Input
                  id="display_name"
                  value={form.display_name}
                  onChange={(e) => patch({ display_name: e.target.value })}
                  placeholder={displayNamePlaceholder}
                  maxLength={100}
                  autoFocus
                />
              </div>
              <div className="grid gap-1.5">
                <Label htmlFor="server_url">Server URL</Label>
                <Input
                  id="server_url"
                  value={form.server_url}
                  onChange={(e) => patch({ server_url: e.target.value })}
                  placeholder="https://example.com/mcp"
                  inputMode="url"
                  className="font-mono text-[13px]"
                />
                <p className="text-xs text-subtle">
                  A streamable-HTTP MCP endpoint, or a builtin:// server served
                  by GateOS itself.
                </p>
              </div>
              <div className="grid gap-1.5">
                <Label htmlFor="description">Description (optional)</Label>
                <Textarea
                  id="description"
                  value={form.description}
                  onChange={(e) => patch({ description: e.target.value })}
                  placeholder="What is this server used for?"
                  maxLength={500}
                  rows={2}
                />
              </div>
            </form>
          </StepShell>
        ) : null}

        {step === 2 ? (
          <StepShell
            title="Authentication"
            description="How the gateway should authenticate to the upstream server."
          >
            <form
              className="grid gap-4"
              onSubmit={(event) => {
                event.preventDefault();
                submitAuth();
              }}
             
            >
              <AuthTypePicker
                value={form.auth_type}
                onChange={(auth_type) => patch({ auth_type, credential: auth_type === "none" ? "" : form.credential })}
              />
              {form.auth_type === "bearer" ? (
                <div className="grid gap-1.5">
                  <Label htmlFor="credential">Bearer token</Label>
                  <Input
                    id="credential"
                    type="password"
                    value={form.credential}
                    onChange={(e) => patch({ credential: e.target.value })}
                    placeholder={
                      form.server_url.trim().startsWith("builtin://")
                        ? "TypeSafe API key (ts_live_…)"
                        : "ghp_… or any bearer token"
                    }
                    autoComplete="new-password"
                    spellCheck={false}
                    autoFocus
                  />
                  <p className="text-xs text-subtle">
                    Stored AES-encrypted and write-only: never returned or
                    displayed again. Use a dedicated, revocable key — not your
                    primary one — since the gateway operator holds credentials
                    server-side to call upstreams on your behalf.
                  </p>
                </div>
              ) : (
                <p className="flex items-center gap-2 rounded-md border border-line bg-raised px-3 py-2.5 text-[13px] text-muted">
                  <ShieldOff className="size-4 shrink-0 text-subtle" aria-hidden />
                  No credential — the gateway sends requests without an
                  Authorization header.
                </p>
              )}
            </form>
          </StepShell>
        ) : null}

        {step === 3 && isOauth ? (
          <StepShell
            title="Authorize"
            description="Reachability is checked during authorization, not before."
          >
            <div className="rounded-md border border-line bg-raised px-3.5 py-3 text-[13px] text-muted">
              When you create the connection the provider&apos;s consent screen
              opens. Approving it stores encrypted tokens for this connection —
              no pre-check is needed here.
            </div>
          </StepShell>
        ) : null}
        {step === 3 && !isOauth ? (
          <StepShell
            title="Validate"
            description="A reachability and handshake check. Nothing is saved yet."
          >
            {validating ? (
              <div className="flex items-center gap-3 rounded-md border border-line bg-raised px-4 py-5 text-[13px] text-muted">
                <Loader className="size-4 animate-spin" aria-hidden />
                Contacting {form.server_url}…
              </div>
            ) : testResult ? (
              <ValidationResult
                result={testResult}
                onRetry={() => void runValidation()}
                onSwitchToOauth={
                  form.auth_type === "bearer"
                    ? () => patch({ auth_type: "oauth", credential: "" })
                    : undefined
                }
              />
            ) : null}
          </StepShell>
        ) : null}

        {step === 4 ? (
          <StepShell
            title="Review and create"
            description="Double-check before the gateway stores the connection."
          >
            <dl className="grid min-w-0 gap-3 overflow-hidden rounded-md border border-line bg-raised p-4 text-[13px]">
              <Row label="Name">
                <span className="font-medium text-fg">{form.display_name.trim()}</span>
              </Row>
              <Row label="Server URL">
                <span className="font-mono text-xs text-fg">{form.server_url.trim()}</span>
              </Row>
              <Row label="Auth">
                <Badge variant={form.auth_type === "bearer" ? "info" : "default"}>
                  {form.auth_type === "bearer"
                    ? "bearer token"
                    : form.auth_type === "oauth"
                      ? "provider sign-in (OAuth)"
                      : "none"}
                </Badge>
              </Row>
              {form.description.trim() ? (
                <Row label="Description">{form.description.trim()}</Row>
              ) : null}
              <Row label="Handshake">
                {testResult?.ok ? (
                  <span className="flex items-center gap-1.5 text-success">
                    <CircleCheck className="size-3.5 shrink-0" aria-hidden />
                    ok
                    {testResult.server_info
                      ? ` · ${handshakeLabel(testResult.server_info.name, testResult.server_info.version)}`
                      : ""}
                  </span>
                ) : (
                  <span className="text-warning">not verified yet</span>
                )}
              </Row>
            </dl>
          </StepShell>
        ) : null}

        {stepError ? (
          <p role="alert" className="mt-4 text-[13px] text-danger">
            {stepError}
          </p>
        ) : null}
      </CardContent>

      <div className="flex items-center justify-between gap-3 border-t border-line px-6 py-3.5">
        <Button
          variant="ghost"
          onClick={back}
          disabled={!hasNext}
          className={cn(!hasNext && "invisible")}
        >
          <ArrowLeft />
          Back
        </Button>
        <div className="flex items-center gap-2">
          {step === 0 ? (
            <Button variant="secondary" onClick={() => pickTemplate("custom")}>
              Custom URL
              <ArrowRight />
            </Button>
          ) : null}
          {step === 3 && !isOauth ? (
            // Validate step: the primary is either Continue (handshake ok) or
            // a single Re-run action — never two identically-labelled buttons.
            testResult?.ok ? (
              <Button onClick={() => setStep(4)}>
                Continue
                <ArrowRight />
              </Button>
            ) : (
              <Button
                variant="secondary"
                onClick={() => void runValidation()}
                disabled={validating}
              >
                {validating ? <Loader className="animate-spin" /> : null}
                Re-run check
              </Button>
            )
          ) : (
            <Button
              type="button"
              onClick={advance}
            >
              {step === 4 ? <Check /> : null}
              {nextLabel}
            </Button>
          )}
        </div>
      </div>
    </Card>
  );
}

function StepShell({
  title,
  description,
  children,
}: {
  title: string;
  description: string;
  children: React.ReactNode;
}) {
  return (
    <div className="mx-auto w-full max-w-xl">
      <h2 className="text-[15px] font-semibold tracking-tight">{title}</h2>
      <p className="mt-1 text-[13px] text-muted">{description}</p>
      <div className="mt-5">{children}</div>
    </div>
  );
}

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    // min-w-0 overrides every grid item's default `min-width: auto`, so a long
    // unbreakable value (e.g. an upstream server version) truncates instead of
    // blowing the card out sideways.
    <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
      <dt className="shrink-0 text-subtle">{label}</dt>
      <dd className="min-w-0 truncate text-right">{children}</dd>
    </div>
  );
}

function AuthTypePicker({
  value,
  onChange,
}: {
  value: "none" | "bearer" | "oauth";
  onChange: (value: "none" | "bearer" | "oauth") => void;
}) {
  const options: { value: "none" | "bearer" | "oauth"; title: string; description: string; icon: React.ComponentType<{ className?: string }> }[] = [
    {
      value: "none",
      title: "No authentication",
      description: "For public or network-internal MCP servers.",
      icon: ShieldOff,
    },
    {
      value: "bearer",
      title: "Bearer token",
      description: "Gateway sends Authorization: Bearer <token>.",
      icon: KeyRound,
    },
    {
      value: "oauth",
      title: "Provider sign-in",
      description: "OAuth with the provider (e.g. Notion). You consent in the provider window.",
      icon: PlugZap,
    },
  ];

  return (
    <div className="grid gap-2 sm:grid-cols-3" role="radiogroup" aria-label="Auth type">
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={value === option.value}
          onClick={() => onChange(option.value)}
          className={cn(
            "flex items-start gap-3 rounded-md border px-3.5 py-3 text-left transition focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent",
            value === option.value
              ? "border-accent/60 bg-accent-soft"
              : "border-line bg-raised hover:bg-raised/60",
          )}
        >
          <option.icon
            className={cn(
              "mt-0.5 size-4 shrink-0",
              value === option.value ? "text-accent" : "text-subtle",
            )}
            aria-hidden
          />
          <span>
            <span className="block text-sm font-medium">{option.title}</span>
            <span className="mt-0.5 block text-xs text-subtle">
              {option.description}
            </span>
          </span>
        </button>
      ))}
    </div>
  );
}

function ValidationResult({
  result,
  onRetry,
  onSwitchToOauth,
}: {
  result: TestResult;
  onRetry: () => void;
  onSwitchToOauth?: () => void;
}) {
  if (result.ok) {
    return (
      <div
        className="rounded-md border border-success/30 bg-raised px-4 py-4"
        role="status"
      >
        <p className="flex items-center gap-2 text-[13px] font-medium text-success">
          <CircleCheck className="size-4" aria-hidden />
          Server is reachable
        </p>
        <dl className="tnum mt-3 grid gap-1.5 text-[13px]">
          {result.server_info ? (
            <>
              <Line label="Server" value={handshakeLabel(result.server_info.name, result.server_info.version)} />
              <Line label="Protocol" value={result.server_info.protocol_version} />
            </>
          ) : null}
          <Line label="Latency" value={`${result.latency_ms ?? "?"} ms`} />
        </dl>
      </div>
    );
  }

  const explanations: Record<string, string> = {
    invalid_url: "The URL could not be parsed. Double-check the scheme (https://) and host.",
    unsupported_transport: "The URL exists but does not speak streamable HTTP. Check the endpoint path.",
    network_error: "The host could not be reached — it may be down, internal, or firewalled from the gateway.",
    timeout: "The server accepted the connection but did not answer in time. Try again.",
    auth_failed: "The server rejected the credential (401). Confirm the token is valid and not expired.",
    protocol_error: "The endpoint responded but not with an MCP handshake. Is it really an MCP server?",
    ssrf_blocked: "The gateway blocks requests to private/internal networks by policy.",
  };
  const hint = result.error
    ? (explanations[result.error.code] ?? result.error.message)
    : "Unknown failure.";
  // The backend's canned explanation often restates the hint; showing both
  // reads as one broken run-on sentence. Show the raw detail only when it adds
  // information.
  const rawMessage = result.error?.message;
  const rawAddsInfo = rawMessage && rawMessage !== hint && !hint.startsWith(rawMessage.slice(0, 40));

  return (
    <div className="rounded-md border border-danger/30 bg-raised px-4 py-4" role="alert">
      <p className="flex items-center gap-2 text-[13px] font-medium text-danger">
        <CircleX className="size-4" aria-hidden />
        Validation failed{result.error ? ` · ${result.error.code}` : ""}
      </p>
      <p className="mt-2 text-[13px] leading-relaxed text-muted">{hint}</p>
      {rawAddsInfo ? (
        <p className="mt-1 break-all font-mono text-xs text-subtle">{rawMessage}</p>
      ) : null}
      <div className="mt-3 flex items-center gap-2">
        <Button variant="secondary" size="sm" onClick={onRetry}>
          Retry validation
        </Button>
        {result.error?.code === "auth_failed" && onSwitchToOauth ? (
          <Button variant="secondary" size="sm" onClick={onSwitchToOauth}>
            <PlugZap />
            Use provider sign-in (OAuth)
          </Button>
        ) : null}
      </div>
    </div>
  );
}

function Line({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex justify-between gap-3">
      <dt className="text-subtle">{label}</dt>
      <dd className="text-fg">{value}</dd>
    </div>
  );
}

// Some upstreams self-identify as "<name> <name>/version" (GitHub's MCP server
// reports version `github-mcp-server/remote-…`). Show the suffix once.
function handshakeLabel(name: string, version: string): string {
  if (version === name) return name;
  if (version.startsWith(`${name}/`)) return `${name} ${version.slice(name.length + 1)}`;
  if (version.startsWith(`${name} `)) return version;
  return `${name} ${version}`;
}
