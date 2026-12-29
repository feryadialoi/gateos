"use client";

import {
  Badge,
  Button,
  Choice,
  ChoiceGroup,
  Code,
  CopyButton,
  CopyValue,
  Dialog,
  EmptyState,
  ErrorAlert,
  Field,
  FormError,
  Input,
  Item,
  List,
  Note,
  PageHeader,
  Panel,
  Skeleton,
} from "designos";
import { Code2, KeyRound, ListTree, Plus, Search, ShieldAlert } from "lucide-react";
import { useRouter, useSearchParams } from "next/navigation";
import { useState, useTransition } from "react";
import { toast } from "sonner";
import type { ConnectedAppInfo, GatewayCredential, ToolExposure } from "@/lib/api/types";
import { errorMessage, formatDateTime, relativeTime } from "@/lib/format";
import { mcpEndpoint } from "@/lib/mcp-endpoint";
import {
  useConnectedApps,
  useGatewayCredentials,
  useGatewayMutations,
  useGatewaySettings,
  useRevokeConnectedApp,
  useStandalone,
  useUpdateGatewaySettings,
} from "@/lib/queries";
import { useShowRevoked } from "@/lib/show-revoked";

export function GatewayPage() {
  if (useStandalone()) {
    return (
      <>
        <PageHeader title="Gateway" description="One endpoint for all your tools. Clients on this computer need only the URL." />
        <div className="grid items-start gap-3.5 lg:grid-cols-2">
          <ClientPanel />
          <ToolExposurePanel />
        </div>
      </>
    );
  }
  return <HostedGatewayPage />;
}

/** `?create=1` opens the create dialog, for links from other pages. */
function HostedGatewayPage() {
  const router = useRouter();
  const createLinked = useSearchParams().get("create") === "1";
  const [createOpen, setCreateOpen] = useState(false);
  // True from closing the dialog until the URL has changed, so it does not reopen in between.
  const [closing, startClosing] = useTransition();

  return (
    <>
      <PageHeader
        title="Gateway"
        description="One endpoint for all your tools. Clients reach it with a credential, or by signing in with OAuth."
        actions={
          <Button variant="primary" onClick={() => setCreateOpen(true)}>
            <Plus aria-hidden />
            Create credential
          </Button>
        }
      />

      <div className="grid gap-3.5 lg:grid-cols-2">
        <CredentialsPanel onCreate={() => setCreateOpen(true)} />
        <ClientPanel />
        <ToolExposurePanel />
        <ConnectedAppsPanel />
      </div>

      <CreateDialog
        open={createOpen || (createLinked && !closing)}
        onClose={() => {
          setCreateOpen(false);
          if (createLinked) startClosing(() => router.replace("/gateway"));
        }}
      />
    </>
  );
}

function Rows() {
  return (
    <div className="grid gap-1.5" aria-busy>
      <Skeleton className="h-16" />
      <Skeleton className="h-16" />
    </div>
  );
}

function RevokedToggle({ count, show, onChange }: { count: number; show: boolean; onChange: (show: boolean) => void }) {
  if (count === 0) return null;
  return (
    <Button size="sm" onClick={() => onChange(!show)}>
      {show ? "Hide revoked" : `Show ${count} revoked`}
    </Button>
  );
}

/* --- Credentials --------------------------------------------------------- */

function CredentialsPanel({ onCreate }: { onCreate: () => void }) {
  const credentials = useGatewayCredentials();
  const [revoking, setRevoking] = useState<GatewayCredential | null>(null);
  const [showRevoked, setShowRevoked] = useShowRevoked("credentials");
  const all = credentials.data ?? [];
  const active = all.filter((cred) => !cred.revoked);
  const shown = showRevoked ? all : active;

  return (
    <Panel
      title="Credentials"
      description="A token is shown once, when you create it"
      actions={<RevokedToggle count={all.length - active.length} show={showRevoked} onChange={setShowRevoked} />}
    >
      {credentials.isLoadingError ? (
        <ErrorAlert
          title="Could not load credentials"
          message={errorMessage(credentials.error)}
          onRetry={() => void credentials.refetch()}
          retrying={credentials.isRefetching}
        />
      ) : credentials.isPending ? (
        <Rows />
      ) : shown.length === 0 ? (
        <EmptyState
          icon={KeyRound}
          title={all.length === 0 ? "No credentials yet" : "No active credentials"}
          description="Create one and paste it into the configuration of your MCP client."
          action={<Button onClick={onCreate}>Create credential</Button>}
        />
      ) : (
        <List>
          {shown.map((cred) => (
            <Item
              key={cred.id}
              title={
                <>
                  {cred.name}
                  <Badge tone={cred.revoked ? "bad" : "ok"}>{cred.revoked ? "Revoked" : "Active"}</Badge>
                </>
              }
              description={
                <>
                  <span className="font-mono text-xs">{cred.token_prefix}</span>
                  <br />
                  Created {relativeTime(cred.created_at)}.{" "}
                  {cred.last_used_at ? `Last used ${relativeTime(cred.last_used_at)}.` : "Never used."}{" "}
                  {cred.expires_at ? `Expires ${formatDateTime(cred.expires_at)}.` : "Does not expire."}
                </>
              }
              end={
                cred.revoked ? null : (
                  <Button variant="danger" size="sm" onClick={() => setRevoking(cred)}>
                    Revoke
                  </Button>
                )
              }
            />
          ))}
        </List>
      )}
      <RevokeDialog credential={revoking} onClose={() => setRevoking(null)} />
    </Panel>
  );
}

const CREATE_FORM = "create-credential";

function CreateDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { create } = useGatewayMutations();
  const [name, setName] = useState("");
  const [expiry, setExpiry] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<{ token: string; name: string } | null>(null);

  function close() {
    setName("");
    setExpiry("");
    setError(null);
    setCreated(null);
    onClose();
  }

  function submit(event: React.SubmitEvent) {
    event.preventDefault();
    if (create.isPending) return;
    if (!name.trim()) {
      setError("Enter a name.");
      return;
    }
    setError(null);
    create.mutate(
      { name: name.trim(), expires_at: expiry ? new Date(expiry).toISOString() : null },
      {
        onSuccess: (result) => setCreated({ token: result.token, name: result.name }),
        onError: (failure) => setError(errorMessage(failure)),
      },
    );
  }

  if (created) {
    return (
      <Dialog
        open
        requireAction
        onOpenChange={close}
        title={`Copy the token of ${created.name}`}
        description="This is the only time it is shown. If you lose it, create a new credential."
        footer={
          <Button variant="primary" onClick={close}>
            I saved the token
          </Button>
        }
      >
        <CopyValue value={created.token} label="Copy token" />
      </Dialog>
    );
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && close()}
      title="Create credential"
      description="Name it after the client that will use it."
      footer={
        <>
          <Button onClick={close}>Cancel</Button>
          <Button variant="primary" type="submit" form={CREATE_FORM} disabled={create.isPending}>
            {create.isPending ? "Creating…" : "Create credential"}
          </Button>
        </>
      }
    >
      <form id={CREATE_FORM} className="ds-form" onSubmit={submit} noValidate>
        <Field id="cred-name" label="Name">
          <Input
            id="cred-name"
            value={name}
            onChange={(event) => {
              setName(event.target.value);
              setError(null);
            }}
            placeholder="My Claude key"
            maxLength={100}
            autoComplete="off"
            autoFocus
          />
        </Field>
        <Field id="cred-expiry" label="Expires (optional)" hint="Leave empty for a credential that does not expire.">
          <Input id="cred-expiry" type="datetime-local" value={expiry} onChange={(event) => setExpiry(event.target.value)} />
        </Field>
        {error ? <FormError>{error}</FormError> : null}
      </form>
    </Dialog>
  );
}

function RevokeDialog({ credential, onClose }: { credential: GatewayCredential | null; onClose: () => void }) {
  const { revoke } = useGatewayMutations();

  return (
    <Dialog
      open={credential !== null}
      onOpenChange={(open) => !open && onClose()}
      title={`Revoke ${credential?.name ?? "credential"}?`}
      description="Clients that use it lose access at once, and their open sessions end. This cannot be undone."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="danger-solid"
            disabled={revoke.isPending}
            onClick={() => {
              if (!credential) return;
              revoke.mutate(credential.id, {
                onSuccess: () => {
                  toast.success(`${credential.name} revoked`);
                  onClose();
                },
                onError: (error) => toast.error(errorMessage(error)),
              });
            }}
          >
            {revoke.isPending ? "Revoking…" : "Revoke credential"}
          </Button>
        </>
      }
    />
  );
}

/* --- Client setup -------------------------------------------------------- */

function ClientPanel() {
  const standalone = useStandalone();
  const endpoint = mcpEndpoint();
  const config = JSON.stringify(
    { mcpServers: { gateos: standalone ? { url: endpoint } : { url: endpoint, headers: { Authorization: "Bearer go_..." } } } },
    null,
    2,
  );

  return (
    <Panel
      title="Connect a client"
      description="Add this to the configuration of your MCP client"
      actions={<CopyButton look="text" value={config} label="Copy JSON" />}
    >
      <div className="grid gap-3">
        <div className="flex flex-wrap items-center gap-2 text-[13px] text-muted">
          Endpoint
          <CopyValue value={endpoint} label="Copy URL" />
        </div>
        <Code>{config}</Code>
        {standalone ? (
          <Note icon={<ShieldAlert aria-hidden />}>
            No token is needed. The endpoint only answers programs on this computer, while GateOS runs.
          </Note>
        ) : (
          <Note icon={<ShieldAlert aria-hidden />}>
            Replace <span className="font-mono text-fg">go_...</span> with your token. Clients that support OAuth need only the
            URL.
          </Note>
        )}
      </div>
    </Panel>
  );
}

/* --- Tool exposure ------------------------------------------------------- */

const EXPOSURE_OPTIONS: { value: ToolExposure; icon: typeof Search; title: string; body: string; saved: string }[] = [
  {
    value: "full",
    icon: ListTree,
    title: "Full list",
    body: "The client sees every tool of every enabled connection.",
    saved: "The full tool list is on.",
  },
  {
    value: "search",
    icon: Search,
    title: "Tool search",
    body: "The client sees two tools: one to search and one to call. The agent looks up what it needs, so its context stays small.",
    saved: "Tool search is on.",
  },
  {
    value: "code",
    icon: Code2,
    title: "Code mode",
    body: "The client sees two tools: one to search and one to run code. The agent writes one JavaScript program that calls several tools, and only its result comes back.",
    saved: "Code mode is on.",
  },
];

function ToolExposurePanel() {
  const settings = useGatewaySettings();
  const update = useUpdateGatewaySettings();
  const current = settings.data?.tool_exposure;

  function choose(option: (typeof EXPOSURE_OPTIONS)[number]) {
    if (option.value === current || update.isPending) return;
    toast.promise(update.mutateAsync({ tool_exposure: option.value }), {
      loading: "Saving…",
      success: `${option.saved} Reconnect your MCP clients to load the new tool list.`,
      error: errorMessage,
    });
  }

  return (
    <Panel title="Tool exposure" description="How clients see your tools">
      {settings.isLoadingError ? (
        <ErrorAlert
          title="Could not load this setting"
          message={errorMessage(settings.error)}
          onRetry={() => void settings.refetch()}
          retrying={settings.isRefetching}
        />
      ) : settings.isPending ? (
        <Rows />
      ) : (
        <ChoiceGroup label="Tool exposure" className="grid gap-1.5">
          {EXPOSURE_OPTIONS.map((option) => (
            <Choice
              key={option.value}
              role="radio"
              aria-checked={option.value === current}
              tabIndex={option.value === current ? 0 : -1}
              onClick={() => choose(option)}
              icon={option.icon}
              title={option.title}
              description={option.body}
            />
          ))}
        </ChoiceGroup>
      )}
    </Panel>
  );
}

/* --- Connected apps: MCP clients signed in through OAuth ------------------ */

function ConnectedAppsPanel() {
  const apps = useConnectedApps();
  const [showRevoked, setShowRevoked] = useShowRevoked("apps");
  const all = apps.data ?? [];
  const active = all.filter((app) => !app.revoked_at);
  const shown = showRevoked ? all : active;

  return (
    <Panel
      title="Connected apps"
      description="MCP clients that signed in with your account"
      actions={<RevokedToggle count={all.length - active.length} show={showRevoked} onChange={setShowRevoked} />}
    >
      {apps.isLoadingError ? (
        <ErrorAlert
          title="Could not load connected apps"
          message={errorMessage(apps.error)}
          onRetry={() => void apps.refetch()}
          retrying={apps.isRefetching}
        />
      ) : apps.isPending ? (
        <Rows />
      ) : shown.length === 0 ? (
        <p className="py-6 text-center text-[13px] text-muted">
          {all.length === 0 ? "None yet." : "No active apps."} Point an MCP client at the endpoint without a token, and it asks you to sign in.
        </p>
      ) : (
        <List>
          {shown.map((app) => (
            <ConnectedApp key={app.id} app={app} />
          ))}
        </List>
      )}
    </Panel>
  );
}

function ConnectedApp({ app }: { app: ConnectedAppInfo }) {
  const revoke = useRevokeConnectedApp();
  return (
    <Item
      title={
        <>
          {app.client_name}
          <Badge tone={app.revoked_at ? "bad" : "ok"}>{app.revoked_at ? "Revoked" : "Active"}</Badge>
        </>
      }
      description={
        <>
          Scope <span className="font-mono text-xs">{app.scopes}</span>. Connected {relativeTime(app.created_at)}.{" "}
          {app.last_used_at ? `Last used ${relativeTime(app.last_used_at)}.` : "Never used."} Expires{" "}
          {formatDateTime(app.expires_at)}.
        </>
      }
      end={
        app.revoked_at ? null : (
          <Button
            variant="danger"
            size="sm"
            disabled={revoke.isPending}
            onClick={() =>
              toast.promise(revoke.mutateAsync(app.id), {
                loading: "Revoking…",
                success: `${app.client_name} revoked`,
                error: errorMessage,
              })
            }
          >
            Revoke
          </Button>
        )
      }
    />
  );
}
