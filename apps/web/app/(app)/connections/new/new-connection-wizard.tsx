"use client";

import {
  Alert,
  Badge,
  Button,
  Choice,
  ChoiceGroup,
  Detail,
  Details,
  Field,
  FormError,
  Input,
  Note,
  PageHeader,
  Panel,
  Spinner,
  Stepper,
  Textarea,
} from "designos";
import {
  ArrowLeft,
  ArrowRight,
  CircleCheck,
  GitBranch,
  KeyRound,
  ListChecks,
  NotebookText,
  PlugZap,
  ShieldOff,
} from "lucide-react";
import { useRouter } from "next/navigation";
import React, { useState } from "react";
import { toast } from "sonner";
import { z } from "zod";
import { api, ApiError } from "@/lib/api/client";
import type { TestResult } from "@/lib/api/types";
import { useConnectionMutations } from "@/lib/queries";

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
      setStepError("Enter the bearer token. It has at least 8 characters.");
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
            const opened = await startOauth(connection.id);
            return opened ? "Opening provider sign-in…" : `${connection.display_name} created, but not signed in yet`;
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

  const validateStep = step === 3 && !isOauth;

  return (
    <>
      <PageHeader title="Add connection" description="Connect an MCP server. Nothing is saved until the last step." />
      <Panel className="mx-auto max-w-3xl">
        <Stepper label="Connection steps" steps={railSteps} current={step} onSelect={setStep} />

        <div className="mx-auto w-full max-w-xl py-7">
          {step === 0 ? (
            <StepBody title="Pick a starting point" description="A preset fills in the address. You can change everything later.">
              <div className="grid gap-1.5 sm:grid-cols-2">
                {templates.map((template) => (
                  <Choice
                    key={template.id}
                    icon={template.icon}
                    title={template.name}
                    description={template.hint}
                    onClick={() => pickTemplate(template.id)}
                  />
                ))}
              </div>
            </StepBody>
          ) : null}

          {step === 1 ? (
            <StepBody title="Connection details" description="Its name in GateOS, and where it is.">
              <form
                id={STEP_FORM}
                className="ds-form"
                noValidate
                onSubmit={(event) => {
                  event.preventDefault();
                  submitDetails();
                }}
              >
                <Field id="display_name" label="Display name">
                  <Input
                    id="display_name"
                    value={form.display_name}
                    onChange={(e) => patch({ display_name: e.target.value })}
                    placeholder={displayNamePlaceholder}
                    maxLength={100}
                    autoFocus
                  />
                </Field>
                <Field
                  id="server_url"
                  label="Server URL"
                  hint="An MCP address that speaks streamable HTTP, or a builtin:// server that GateOS runs itself."
                >
                  <Input
                    id="server_url"
                    className="ds-mono"
                    value={form.server_url}
                    onChange={(e) => patch({ server_url: e.target.value })}
                    placeholder="https://example.com/mcp"
                    inputMode="url"
                  />
                </Field>
                <Field id="description" label="Description (optional)">
                  <Textarea
                    id="description"
                    value={form.description}
                    onChange={(e) => patch({ description: e.target.value })}
                    placeholder="What is this server used for?"
                    maxLength={500}
                    rows={2}
                  />
                </Field>
              </form>
            </StepBody>
          ) : null}

          {step === 2 ? (
            <StepBody title="Authentication" description="How GateOS signs in to this server.">
              <form
                id={STEP_FORM}
                className="ds-form"
                noValidate
                onSubmit={(event) => {
                  event.preventDefault();
                  submitAuth();
                }}
              >
                <ChoiceGroup label="Authentication" className="grid gap-1.5">
                  {AUTH_OPTIONS.map((option) => (
                    <Choice
                      key={option.value}
                      role="radio"
                      aria-checked={form.auth_type === option.value}
                      tabIndex={form.auth_type === option.value ? 0 : -1}
                      icon={option.icon}
                      title={option.title}
                      description={option.description}
                      onClick={() =>
                        patch({ auth_type: option.value, credential: option.value === "none" ? "" : form.credential })
                      }
                    />
                  ))}
                </ChoiceGroup>
                {form.auth_type === "bearer" ? (
                  <Field
                    id="credential"
                    label="Bearer token"
                    hint="Stored encrypted and never shown again. The operator of this gateway can use it to call the server for you, so prefer a separate token that you can revoke."
                  >
                    <Input
                      id="credential"
                      type="password"
                      value={form.credential}
                      onChange={(e) => patch({ credential: e.target.value })}
                      placeholder={
                        form.server_url.trim().startsWith("builtin://") ? "TypeSafe API key (ts_live_…)" : "ghp_… or any bearer token"
                      }
                      autoComplete="new-password"
                      spellCheck={false}
                    />
                  </Field>
                ) : null}
              </form>
            </StepBody>
          ) : null}

          {step === 3 && isOauth ? (
            <StepBody title="Authorize" description="You sign in with the provider after creating the connection.">
              <Alert tone="info">
                When you create the connection, the provider&apos;s sign-in opens. After you approve, GateOS stores the tokens
                encrypted and reads the tool list.
              </Alert>
            </StepBody>
          ) : null}

          {validateStep ? (
            <StepBody title="Validate" description="GateOS contacts the server now. Nothing is saved yet.">
              {validating || !testResult ? (
                <p className="flex items-center gap-2.5 rounded-xl bg-card px-4 py-4 text-[13px] text-muted [overflow-wrap:anywhere]" role="status">
                  <Spinner />
                  Contacting {form.server_url}
                </p>
              ) : (
                <ValidationResult
                  result={testResult}
                  onSwitchToOauth={
                    form.auth_type === "bearer" ? () => patch({ auth_type: "oauth", credential: "" }) : undefined
                  }
                />
              )}
            </StepBody>
          ) : null}

          {step === 4 ? (
            <StepBody title="Review and create" description="Check the details, then create the connection.">
              <Details className="grid-cols-1!">
                <Detail label="Name">{form.display_name.trim()}</Detail>
                <Detail label="Server URL">
                  <span className="font-mono text-xs">{form.server_url.trim()}</span>
                </Detail>
                <Detail label="Authentication">
                  {AUTH_OPTIONS.find((option) => option.value === form.auth_type)?.title}
                </Detail>
                {form.description.trim() ? <Detail label="Description">{form.description.trim()}</Detail> : null}
                <Detail label="Server check">
                  {testResult?.ok ? (
                    <>
                      <Badge tone="ok">Passed</Badge>
                      {testResult.server_info
                        ? handshakeLabel(testResult.server_info.name, testResult.server_info.version)
                        : null}
                    </>
                  ) : (
                    "Happens after you sign in with the provider"
                  )}
                </Detail>
              </Details>
            </StepBody>
          ) : null}

          {stepError ? <FormError className="mt-4">{stepError}</FormError> : null}
        </div>

        <div className="flex items-center justify-between gap-3 border-t border-line pt-4">
          {step > 0 ? (
            <Button variant="ghost" onClick={back}>
              <ArrowLeft aria-hidden />
              Back
            </Button>
          ) : (
            <Note>Choose a preset to continue.</Note>
          )}
          {step === 1 || step === 2 ? (
            <Button variant="primary" type="submit" form={STEP_FORM}>
              Next
              <ArrowRight aria-hidden />
            </Button>
          ) : validateStep && !testResult?.ok ? (
            <Button onClick={advance} disabled={validating}>
              {validating ? "Checking…" : "Check again"}
            </Button>
          ) : step === 3 ? (
            <Button variant="primary" onClick={advance}>
              Continue
              <ArrowRight aria-hidden />
            </Button>
          ) : step === 4 ? (
            <Button variant="primary" onClick={advance} disabled={create.isPending}>
              {create.isPending ? "Creating…" : isOauth ? "Create and sign in" : "Create connection"}
            </Button>
          ) : null}
        </div>
      </Panel>
    </>
  );
}

/** Next in the footer submits the form of the current step, the same as Enter. */
const STEP_FORM = "connection-step";

const AUTH_OPTIONS = [
  {
    value: "none",
    title: "No authentication",
    description: "For public servers. GateOS sends no Authorization header.",
    icon: ShieldOff,
  },
  {
    value: "bearer",
    title: "Bearer token",
    description: "GateOS sends your token with each request.",
    icon: KeyRound,
  },
  {
    value: "oauth",
    title: "Provider sign-in",
    description: "You approve access in the provider's own window, for example Notion.",
    icon: PlugZap,
  },
] as const;

function StepBody({ title, description, children }: { title: string; description: string; children: React.ReactNode }) {
  return (
    <section>
      <h2 className="text-lg font-semibold tracking-tight">{title}</h2>
      <p className="mt-1 text-[13px] text-muted">{description}</p>
      <div className="mt-5">{children}</div>
    </section>
  );
}

const FAILURE_HINTS: Record<string, string> = {
  invalid_url: "The URL could not be read. Check that it starts with https:// and that the host is right.",
  unsupported_transport: "The address exists but does not speak streamable HTTP. Check the path.",
  network_error: "The host could not be reached. It may be down, internal, or blocked by a firewall.",
  timeout: "The server did not answer in time. Try again.",
  auth_failed: "The server refused the credential (401). Check that the token is valid and has not expired.",
  protocol_error: "The address answered, but not as an MCP server.",
  ssrf_blocked: "This gateway does not allow private or internal addresses.",
};

function ValidationResult({ result, onSwitchToOauth }: { result: TestResult; onSwitchToOauth?: () => void }) {
  if (result.ok) {
    return (
      <div role="status" className="grid gap-1.5">
        <p className="flex items-center gap-2 text-sm font-medium text-success">
          <CircleCheck className="size-4" aria-hidden />
          The server works
        </p>
        <Details className="mt-2">
          {result.server_info ? (
            <>
              <Detail label="Server">{handshakeLabel(result.server_info.name, result.server_info.version)}</Detail>
              <Detail label="Protocol">{result.server_info.protocol_version}</Detail>
            </>
          ) : null}
          {result.latency_ms == null ? null : <Detail label="Answered in">{result.latency_ms} ms</Detail>}
        </Details>
      </div>
    );
  }

  const code = result.error?.code;
  const message = result.error?.message;
  const hint = (code && FAILURE_HINTS[code]) ?? message ?? "The server did not say why.";

  return (
    <Alert
      role="alert"
      tone="bad"
      title="The server check failed"
      action={
        code === "auth_failed" && onSwitchToOauth ? (
          <Button size="sm" onClick={onSwitchToOauth}>
            Use provider sign-in
          </Button>
        ) : null
      }
    >
      {hint}
      {message && message !== hint ? <p className="mt-2 font-mono text-xs">{message}</p> : null}
    </Alert>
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
