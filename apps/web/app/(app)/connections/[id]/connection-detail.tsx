"use client";

import {
  Badge,
  Button,
  Code,
  CopyValue,
  Detail,
  Details,
  Dialog,
  EmptyState,
  ErrorAlert,
  Field,
  FormError,
  IconButton,
  Input,
  List,
  Menu,
  MenuItem,
  MenuSeparator,
  PageHeader,
  Panel,
  Segmented,
  Skeleton,
  Spinner,
  Switch,
  Tab,
  TabList,
  TabPanel,
  Tabs,
  Textarea,
} from "designos";
import { ArrowLeft, CircleCheck, CircleX, Ellipsis, LogIn, Network, Pencil, PlugZap, RefreshCw, Trash2, Wrench } from "lucide-react";
import Link from "next/link";
import { useParams, usePathname, useRouter, useSearchParams } from "next/navigation";
import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { ConnectionStatus, needsProviderSignIn } from "@/components/connection-status";
import { ToolItem } from "@/components/tool-item";
import { api, ApiError } from "@/lib/api/client";
import type { CapabilitySnapshot, Connection, ConnectionAuthType } from "@/lib/api/types";
import { toastConnectionTest } from "@/lib/connection-test";
import { errorMessage, formatDateTime, relativeTime } from "@/lib/format";
import { useCapabilities, useConnection, useConnectionMutations } from "@/lib/queries";

const AUTH_LABEL: Record<ConnectionAuthType, string> = {
  none: "None",
  bearer: "Bearer token",
  oauth: "Provider sign-in",
};

/** The API passes on the raw transport error, so a refused credential gets a plain sentence here. */
function importErrorMessage(error: unknown): string {
  const message = errorMessage(error);
  return /\bHTTP 401\b/.test(message)
    ? "The server refused the credential (401). Sign in again, or edit the connection and enter a new token."
    : message;
}

/** The standalone app has one exported page, `_`, for every connection, so there the address holds the id. */
function useConnectionId() {
  const { id } = useParams<{ id: string }>();
  const pathname = usePathname();
  return id === "_" ? (pathname.split("/")[2] ?? id) : id;
}

export function ConnectionDetail() {
  const id = useConnectionId();
  const connection = useConnection(id);
  const capabilities = useCapabilities(id);
  const { enable, disable, test, refresh } = useConnectionMutations(id);
  const [dialog, setDialog] = useState<"edit" | "delete" | null>(null);

  // Post-authorization feedback (redirect target of the provider OAuth callback).
  const authorized = useSearchParams().get("authorized") === "1";
  useEffect(() => {
    if (authorized) toast.success("Provider connected. Its tools are being imported.");
  }, [authorized]);

  // A connection without a captured snapshot (fresh create or failed import)
  // runs the handshake once per visit. After a failure the button is there; the
  // ref stays set, because trying again here would repeat without end.
  const importedFor = useRef<string | null>(null);
  const importTools = refresh.mutate;
  // Before the provider sign-in the server refuses GateOS, so there is nothing to read yet.
  const needsSignIn = connection.data ? needsProviderSignIn(connection.data) : false;
  const needsImport = Boolean(
    connection.data?.enabled && !needsSignIn && capabilities.data && !capabilities.data.captured_at,
  );
  useEffect(() => {
    if (!needsImport || importedFor.current === id) return;
    importedFor.current = id;
    importTools(id);
  }, [id, needsImport, importTools]);

  if (connection.isPending) {
    return (
      <div className="grid gap-3.5" aria-busy>
        <Skeleton className="h-14 max-w-sm" />
        <Skeleton className="h-44" />
        <Skeleton className="h-72" />
      </div>
    );
  }

  // A failed refresh keeps the page, unless the connection is gone.
  const missing = connection.error instanceof ApiError && connection.error.status === 404;
  if (connection.isLoadingError || missing) {
    return missing ? (
      <Panel>
        <EmptyState
          icon={Network}
          title="Connection not found"
          description="It was deleted, or it belongs to another account."
          action={
            <Button asChild>
              <Link href="/connections">
                <ArrowLeft aria-hidden />
                Back to connections
              </Link>
            </Button>
          }
        />
      </Panel>
    ) : (
      <ErrorAlert
        title="Could not load this connection"
        message={errorMessage(connection.error)}
        onRetry={() => {
          void connection.refetch();
          if (capabilities.isLoadingError) void capabilities.refetch();
        }}
        retrying={connection.isRefetching}
      />
    );
  }

  const conn = connection.data;
  const name = conn.display_name;
  const toggling = enable.isPending || disable.isPending;
  // Providers end a sign-in after a while. Only a new one helps then.
  const signInFailed = conn.auth_type === "oauth" && conn.has_credential && conn.last_test_ok === false;

  function refreshTools() {
    toast.promise(refresh.mutateAsync(conn.id), {
      loading: "Reading the tool list…",
      success: (snapshot) => `Imported ${snapshot.tools.length} ${snapshot.tools.length === 1 ? "tool" : "tools"}`,
      error: importErrorMessage,
    });
  }

  function authorize() {
    toast.promise(
      api.startAuthorization(conn.id).then((started) => {
        window.location.href = started.authorization_url;
      }),
      { loading: "Contacting the provider…", success: "Opening the provider sign-in…", error: errorMessage },
    );
  }

  return (
    <>
      <Link href="/connections" className="ds-link mb-3 inline-flex items-center gap-1.5 text-[13px]">
        <ArrowLeft className="size-3.5" aria-hidden />
        All connections
      </Link>
      <PageHeader
        title={name}
        badge={<ConnectionStatus connection={conn} />}
        description={conn.description}
        actions={
          <>
            <label className="ds-switch-row mr-2">
              <Switch
                checked={conn.enabled}
                disabled={toggling}
                onChange={(on) =>
                  toast.promise((on ? enable : disable).mutateAsync(conn.id), {
                    loading: `${on ? "Enabling" : "Disabling"} ${name}…`,
                    success: `${name} ${on ? "enabled" : "disabled"}`,
                    error: errorMessage,
                  })
                }
              />
              Enabled
            </label>
            <Button disabled={test.isPending} onClick={() => toastConnectionTest(test.mutateAsync(conn.id), name)}>
              <PlugZap aria-hidden />
              Test
            </Button>
            {needsSignIn || signInFailed ? (
              <Button variant="primary" onClick={authorize}>
                {needsSignIn ? "Sign in with provider" : "Sign in again"}
              </Button>
            ) : null}
            <Menu
              trigger={
                <IconButton aria-label="More actions">
                  <Ellipsis aria-hidden />
                </IconButton>
              }
            >
              <MenuItem onSelect={() => setDialog("edit")}>
                <Pencil aria-hidden />
                Edit
              </MenuItem>
              {conn.auth_type === "oauth" && conn.has_credential && !signInFailed ? (
                <MenuItem onSelect={authorize}>
                  <LogIn aria-hidden />
                  Sign in again
                </MenuItem>
              ) : null}
              <MenuSeparator />
              <MenuItem danger onSelect={() => setDialog("delete")}>
                <Trash2 aria-hidden />
                Delete
              </MenuItem>
            </Menu>
          </>
        }
      />

      <div className="grid gap-3.5">
        <Panel title="Server">
          <ServerDetails conn={conn} snapshot={capabilities.data ?? null} />
        </Panel>
        <Panel
          title="Capabilities"
          description={
            capabilities.data?.captured_at ? `Read from the server ${relativeTime(capabilities.data.captured_at)}` : undefined
          }
          actions={
            <Button size="sm" onClick={refreshTools} disabled={refresh.isPending || needsSignIn}>
              {refresh.isPending ? <Spinner /> : <RefreshCw aria-hidden />}
              Refresh
            </Button>
          }
        >
          {capabilities.isLoadingError && !(capabilities.error instanceof ApiError && capabilities.error.status === 404) ? (
            <ErrorAlert
              title="Could not load capabilities"
              message={errorMessage(capabilities.error)}
              onRetry={() => void capabilities.refetch()}
              retrying={capabilities.isRefetching}
            />
          ) : needsSignIn ? (
            <EmptyState
              icon={Wrench}
              title="Sign in with the provider first"
              description="GateOS reads the tool list right after you approve access."
            />
          ) : refresh.isError && !capabilities.data?.captured_at ? (
            <ErrorAlert
              title="Could not read the tool list"
              message={importErrorMessage(refresh.error)}
              onRetry={refreshTools}
              retrying={refresh.isPending}
            />
          ) : (
            <Capabilities
              loading={capabilities.isPending || (refresh.isPending && !capabilities.data?.captured_at)}
              snapshot={capabilities.data ?? null}
              slug={conn.slug}
            />
          )}
        </Panel>
      </div>

      {dialog === "edit" ? <EditDialog conn={conn} onClose={() => setDialog(null)} /> : null}
      <DeleteDialog conn={conn} open={dialog === "delete"} onClose={() => setDialog(null)} />
    </>
  );
}

function ServerDetails({ conn, snapshot }: { conn: Connection; snapshot: CapabilitySnapshot | null }) {
  const info = snapshot?.server_info;
  return (
    <Details>
      <Detail label="Server URL" className="sm:col-span-2">
        <CopyValue value={conn.server_url} label="Copy URL" />
      </Detail>
      <Detail label="Name for clients">
        <CopyValue value={conn.slug} label="Copy name" />
      </Detail>
      <Detail label="Authentication">
        {AUTH_LABEL[conn.auth_type]}
        {conn.auth_type !== "none" ? (
          <Badge tone={conn.has_credential ? "ok" : "warn"}>{conn.has_credential ? "Saved" : "Missing"}</Badge>
        ) : null}
      </Detail>
      <Detail label="Last test">
        {conn.last_test_ok === true ? <CircleCheck className="text-success" aria-label="Passed" /> : null}
        {conn.last_test_ok === false ? <CircleX className="text-danger" aria-label="Failed" /> : null}
        {conn.last_test_at ? relativeTime(conn.last_test_at) : "Never tested"}
      </Detail>
      <Detail label="Last connected">{conn.last_connected_at ? relativeTime(conn.last_connected_at) : "Never"}</Detail>
      {info ? (
        <Detail label="Server software">
          {info.name} {info.version}
        </Detail>
      ) : null}
      <Detail label="Transport">
        <span className="font-mono text-xs">{conn.transport_type}</span>
      </Detail>
      <Detail label="Created">{formatDateTime(conn.created_at)}</Detail>
      <Detail label="Changed">{formatDateTime(conn.updated_at)}</Detail>
    </Details>
  );
}

function Capabilities({ loading, snapshot, slug }: { loading: boolean; snapshot: CapabilitySnapshot | null; slug: string }) {
  if (loading) {
    return (
      <div className="grid gap-1.5" aria-busy>
        <Skeleton className="h-9 w-64" />
        {Array.from({ length: 4 }, (_, i) => (
          <Skeleton key={i} className="h-16" />
        ))}
      </div>
    );
  }

  if (!snapshot?.captured_at) {
    return (
      <EmptyState
        icon={Wrench}
        title="Nothing imported yet"
        description="GateOS has not read this server's tool list. Use Refresh to do it now."
      />
    );
  }

  // The contract defines tools only; resources and prompts are shown when the
  // snapshot carries them, defensively mapped rather than inventing fields.
  const extra = snapshot as unknown as Record<string, unknown>;
  const asList = (value: unknown) => (Array.isArray(value) ? (value as unknown[]) : []);
  const others = [
    { key: "resources", label: "Resources", items: asList(extra.resources) },
    { key: "prompts", label: "Prompts", items: asList(extra.prompts) },
  ];

  return (
    <Tabs defaultValue="tools">
      <TabList className="mb-3" aria-label="Capabilities">
        <Tab value="tools" count={snapshot.tools.length}>
          Tools
        </Tab>
        {others.map(({ key, label, items }) => (
          <Tab key={key} value={key} count={items.length}>
            {label}
          </Tab>
        ))}
      </TabList>
      <TabPanel value="tools" tabIndex={-1}>
        {snapshot.tools.length === 0 ? (
          <p className="py-6 text-center text-[13px] text-muted">This server offers no tools.</p>
        ) : (
          <List>
            {snapshot.tools.map((tool) => (
              <ToolItem
                key={tool.name}
                title={tool.title ?? tool.name}
                description={tool.description}
                gatewayName={`${slug}__${tool.name}`}
                schema={tool.input_schema}
              />
            ))}
          </List>
        )}
      </TabPanel>
      {others.map(({ key, items }) => (
        <TabPanel key={key} value={key} tabIndex={-1}>
          {items.length === 0 ? (
            <p className="py-6 text-center text-[13px] text-muted">This server offers no {key}.</p>
          ) : (
            <Code>{JSON.stringify(items, null, 2)}</Code>
          )}
        </TabPanel>
      ))}
    </Tabs>
  );
}

const EDIT_FORM = "edit-connection";

function EditDialog({ conn, onClose }: { conn: Connection; onClose: () => void }) {
  const { update } = useConnectionMutations(conn.id);
  const [form, setForm] = useState({
    display_name: conn.display_name,
    description: conn.description ?? "",
    server_url: conn.server_url,
  });
  const [authType, setAuthType] = useState<ConnectionAuthType>(conn.auth_type);
  const [credential, setCredential] = useState("");
  const [error, setError] = useState<string | null>(null);
  const hasToken = conn.auth_type === "bearer" && conn.has_credential;

  function patch(change: Partial<typeof form>) {
    setForm((current) => ({ ...current, ...change }));
    setError(null);
  }

  function save(event: React.SubmitEvent) {
    event.preventDefault();
    if (update.isPending) return;
    if (!form.display_name.trim()) {
      setError("Enter a display name.");
      return;
    }
    if (!URL.canParse(form.server_url.trim())) {
      setError("Enter a full server URL, including https://");
      return;
    }
    if (authType === "bearer" && !hasToken && !credential.trim()) {
      setError("Enter the bearer token of this server.");
      return;
    }
    setError(null);
    update.mutate(
      {
        display_name: form.display_name.trim(),
        description: form.description.trim() || null,
        server_url: form.server_url.trim(),
        auth_type: authType,
        credential: authType === "bearer" && credential.trim() ? credential.trim() : null,
      },
      {
        onSuccess: () => {
          toast.success("Connection updated");
          onClose();
        },
        onError: (failure) => setError(errorMessage(failure)),
      },
    );
  }

  return (
    <Dialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={`Edit ${conn.display_name}`}
      description="After a new URL, refresh the capabilities to load the tools of that server."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={EDIT_FORM} disabled={update.isPending}>
            {update.isPending ? "Saving…" : "Save changes"}
          </Button>
        </>
      }
    >
      <form id={EDIT_FORM} className="ds-form" onSubmit={save} noValidate>
        <Field id="edit-name" label="Display name">
          <Input id="edit-name" value={form.display_name} onChange={(e) => patch({ display_name: e.target.value })} maxLength={100} />
        </Field>
        <Field id="edit-url" label="Server URL">
          <Input
            id="edit-url"
            className="ds-mono"
            value={form.server_url}
            onChange={(e) => patch({ server_url: e.target.value })}
            inputMode="url"
          />
        </Field>
        <Field id="edit-description" label="Description (optional)">
          <Textarea
            id="edit-description"
            value={form.description}
            onChange={(e) => patch({ description: e.target.value })}
            rows={2}
            maxLength={500}
          />
        </Field>
        <div className="ds-field">
          <span className="ds-label">Authentication</span>
          <Segmented<ConnectionAuthType>
            label="Authentication"
            value={authType}
            onChange={setAuthType}
            options={(conn.auth_type === "oauth" ? (["none", "bearer", "oauth"] as const) : (["none", "bearer"] as const)).map(
              (value) => ({ value, label: AUTH_LABEL[value] }),
            )}
          />
        </div>
        {authType === "bearer" ? (
          <Field id="edit-token" label="Bearer token" hint={hasToken ? "A token is saved. Leave this empty to keep it." : undefined}>
            <Input
              id="edit-token"
              type="password"
              value={credential}
              onChange={(e) => {
                setCredential(e.target.value);
                setError(null);
              }}
              autoComplete="new-password"
            />
          </Field>
        ) : null}
        {error ? <FormError>{error}</FormError> : null}
      </form>
    </Dialog>
  );
}

function DeleteDialog({ conn, open, onClose }: { conn: Connection; open: boolean; onClose: () => void }) {
  const { remove } = useConnectionMutations();
  const router = useRouter();

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => !next && onClose()}
      title={`Delete ${conn.display_name}?`}
      description="Its stored credential and tool list are deleted too. Clients that call its tools get errors. This cannot be undone."
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="danger-solid"
            disabled={remove.isPending}
            onClick={() =>
              remove.mutate(conn.id, {
                onSuccess: () => {
                  toast.success(`${conn.display_name} deleted`);
                  router.push("/connections");
                },
                onError: (error) => toast.error(errorMessage(error)),
              })
            }
          >
            {remove.isPending ? "Deleting…" : "Delete connection"}
          </Button>
        </>
      }
    />
  );
}
