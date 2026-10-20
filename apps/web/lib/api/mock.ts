/**
 * In-memory mock of the GateOS Management API, implementing the exact
 * contract in docs/contracts/openapi.yaml. Enabled only when
 * NEXT_PUBLIC_USE_MOCKS=true — never on by default in any build.
 */
import { ApiError } from "@/lib/api/client";
import type {
  AuditEvent,
  Connection,
  ConnectionInput,
  CapabilitySnapshot,
  GatewayCredential,
  NamespacedTool,
  TestResult,
  User,
  VirtualCredentialCreated,
  VirtualServer,
  VirtualServerMapping,
  VirtualServerValidation,
} from "@/lib/api/types";

const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const jitter = () => delay(120 + Math.floor(Math.random() * 220));
const hoursAgo = (h: number) => new Date(Date.now() - h * 3_600_000).toISOString();

let seq = 0;
const uid = () =>
  `f3a7d${(seq++ * 7 + 11).toString(16)}f2b4c5d6e7f809a1b2c3d4e`.slice(0, 36).padEnd(36, "0");

const user: User = {
  id: "a1c3e5f7-8901-4abc-9def-0123456789ab",
  email: "feryadi@example.com",
  display_name: "Feryadi",
  avatar_url: null,
  created_at: hoursAgo(24 * 12),
};

type Conn = Connection & { credential?: string };

const connections: Conn[] = [
  {
    id: "11111111-2222-4333-8844-555555555555",
    display_name: "Notion",
    description: "Notion workspace — search and edit pages.",
    server_url: "https://mcp.notion.com/mcp",
    transport_type: "streamable_http",
    auth_type: "none",
    status: "active",
    enabled: true,
    slug: "notion",
    has_credential: false,
    last_connected_at: hoursAgo(1),
    last_test_at: hoursAgo(1),
    last_test_ok: true,
    created_at: hoursAgo(24 * 9),
    updated_at: hoursAgo(24 * 2),
  },
  {
    id: "99999999-8888-4777-8666-333333333333",
    display_name: "GitHub",
    description: "GitHub — repositories, issues, and files.",
    server_url: "https://api.githubcopilot.com/mcp/",
    transport_type: "streamable_http",
    auth_type: "bearer",
    status: "active",
    enabled: true,
    slug: "github",
    has_credential: true,
    last_connected_at: hoursAgo(3),
    last_test_at: hoursAgo(3),
    last_test_ok: true,
    created_at: hoursAgo(24 * 7),
    updated_at: hoursAgo(24),
  },
];

type ToolDef = {
  name: string;
  title: string;
  description: string;
  input_schema: object;
};

const toolDefs: Record<string, ToolDef[]> = {
  notion: [
    {
      name: "search",
      title: "Search",
      description: "Search across the Notion workspace by title or content.",
      input_schema: {
        type: "object",
        properties: { query: { type: "string" } },
        required: ["query"],
      },
    },
    {
      name: "fetch",
      title: "Fetch",
      description: "Retrieve the contents of a page or database by URL.",
      input_schema: {
        type: "object",
        properties: { url: { type: "string" } },
        required: ["url"],
      },
    },
    {
      name: "create_page",
      title: "Create Page",
      description: "Create a new page inside a given parent.",
      input_schema: {
        type: "object",
        properties: {
          parent: { type: "string" },
          title: { type: "string" },
          content: { type: "string" },
        },
        required: ["parent", "title"],
      },
    },
    {
      name: "update_page",
      title: "Update Page",
      description: "Update the text content of an existing page.",
      input_schema: {
        type: "object",
        properties: { url: { type: "string" }, content: { type: "string" } },
        required: ["url", "content"],
      },
    },
  ],
  github: [
    {
      name: "list_repositories",
      title: "List Repositories",
      description: "List repositories accessible to the authenticated account.",
      input_schema: {
        type: "object",
        properties: { query: { type: "string" }, per_page: { type: "number" } },
      },
    },
    {
      name: "create_issue",
      title: "Create Issue",
      description: "Open a new issue on a repository.",
      input_schema: {
        type: "object",
        properties: {
          repo: { type: "string" },
          title: { type: "string" },
          body: { type: "string" },
        },
        required: ["repo", "title"],
      },
    },
    {
      name: "get_file_contents",
      title: "Get File Contents",
      description: "Fetch the contents of a file at a given ref.",
      input_schema: {
        type: "object",
        properties: {
          repo: { type: "string" },
          path: { type: "string" },
          ref: { type: "string" },
        },
        required: ["repo", "path"],
      },
    },
    {
      name: "list_commits",
      title: "List Commits",
      description: "List recent commits for a repository.",
      input_schema: {
        type: "object",
        properties: { repo: { type: "string" }, limit: { type: "number" } },
        required: ["repo"],
      },
    },
  ],
  generic: [
    {
      name: "ping",
      title: "Ping",
      description: "Health-check the upstream MCP server.",
      input_schema: { type: "object", properties: {} },
    },
  ],
};

/* CapabilitySnapshot.tools items are openapi-typed with input_schema: Record<string, never>;
   bridge the free-form schema objects through never. */
const toolsOf = (key: string): CapabilitySnapshot["tools"] =>
  toolDefs[key].map((t) => ({ ...t, input_schema: t.input_schema as never }));

const capabilitiesBySlug: Record<string, CapabilitySnapshot> = {
  notion: {
    connection_id: connections[0].id,
    server_info: {
      name: "Notion MCP",
      version: "1.4.0",
      protocol_version: "2025-06-18",
    },
    tools: toolsOf("notion"),
    captured_at: hoursAgo(2),
  },
  github: {
    connection_id: connections[1].id,
    server_info: {
      name: "GitHub MCP",
      version: "0.9.2",
      protocol_version: "2025-06-18",
    },
    tools: toolsOf("github"),
    captured_at: hoursAgo(2),
  },
};

const gatewayCredentials: GatewayCredential[] = [
  {
    id: "e6f8a0b2-3c4d-45e6-87f9-a0b1c2d3e4f5",
    name: "My Claude Key",
    token_prefix: "go_9f4a2c1e…",
    expires_at: null,
    last_used_at: hoursAgo(0.2),
    revoked: false,
    created_at: hoursAgo(24 * 6),
  },
];

/* --- virtual servers (ADR-0007) — in-memory demo state ------------------- */

const virtualServers: VirtualServer[] = [
  {
    id: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
    name: "Engineering",
    description: "Tools my coding agent may use.",
    slug: "engineering",
    status: "active",
    endpoint_identifier: "vs_mock_engineering",
    version: 1,
    created_at: hoursAgo(48),
    updated_at: hoursAgo(2),
  },
];

const virtualMappings: VirtualServerMapping[] = [
  {
    id: "bbbbbbbb-cccc-4ddd-8eee-ffffffffffff",
    virtual_server_id: virtualServers[0].id,
    connection_id: connections[1].id,
    connection_name: connections[1].display_name,
    connection_slug: connections[1].slug,
    capability_kind: "tool",
    upstream_name: "list_repositories",
    public_name: "github__list_repositories",
    enabled: true,
    requires_confirmation: false,
    timeout_ms: null,
    maximum_request_bytes: null,
    maximum_response_bytes: null,
    stale: false,
    stale_reason: null,
    accepted_schema_fingerprint: "mock-github-list-repositories",
    current_schema_fingerprint: "mock-github-list-repositories",
    created_at: hoursAgo(47),
    updated_at: hoursAgo(47),
  },
  {
    id: "cccccccc-dddd-4eee-8fff-000000000000",
    virtual_server_id: virtualServers[0].id,
    connection_id: connections[0].id,
    connection_name: connections[0].display_name,
    connection_slug: connections[0].slug,
    capability_kind: "tool",
    upstream_name: "search",
    public_name: "notion__search",
    enabled: true,
    requires_confirmation: false,
    timeout_ms: null,
    maximum_request_bytes: null,
    maximum_response_bytes: null,
    stale: false,
    stale_reason: null,
    accepted_schema_fingerprint: "mock-notion-search",
    current_schema_fingerprint: "mock-notion-search",
    created_at: hoursAgo(46),
    updated_at: hoursAgo(46),
  },
];

const virtualCredentialSecrets = new Map<string, string>();
const virtualCredentials: GatewayCredential[] = [
  {
    id: "dddddddd-eeee-4fff-8000-111111111111",
    name: "Claude Desktop",
    token_prefix: "go_3ab9f7d2…",
    expires_at: null,
    last_used_at: hoursAgo(0.5),
    revoked: false,
    created_at: hoursAgo(30),
  },
];
const virtualCredentialServer = new Map<string, string>([
  [virtualCredentials[0].id, virtualServers[0].id],
]);

function decorateVirtualServer(server: VirtualServer): VirtualServer {
  const mappings = virtualMappings.filter(
    (mapping) => mapping.virtual_server_id === server.id,
  );
  return {
    ...server,
    capability_count: mappings.length,
    enabled_capability_count: mappings.filter((mapping) => mapping.enabled)
      .length,
    stale_capability_count: mappings.filter((mapping) =>
      Boolean(mapping.stale_reason),
    ).length,
    credential_count: virtualCredentials.filter(
      (credential) =>
        !credential.revoked &&
        virtualCredentialServer.get(credential.id) === server.id,
    ).length,
  };
}

function requireVirtualServer(id: string): VirtualServer {
  const server = virtualServers.find((row) => row.id === id);
  if (!server) throw notFound("Virtual server");
  return server;
}

function requireMapping(serverId: string, mappingId: string): VirtualServerMapping {
  const mapping = virtualMappings.find(
    (row) => row.id === mappingId && row.virtual_server_id === serverId,
  );
  if (!mapping) throw notFound("Capability mapping");
  return mapping;
}

function eligibleForVirtualServer(): Array<{
  connection_id: string;
  connection_name: string;
  connection_slug: string;
  connection_status: string;
  capability_kind: "tool";
  upstream_name: string;
  title: string | null;
  description: string | null;
  public_name_default: string;
  upstream_schema: object;
}> {
  return connections
    .filter((connection) => connection.enabled)
    .flatMap((connection) =>
      toolsOf(connection.slug).map((tool) => ({
        connection_id: connection.id,
        connection_name: connection.display_name,
        connection_slug: connection.slug,
        connection_status: connection.status,
        capability_kind: "tool" as const,
        upstream_name: tool.name,
        title: tool.title ?? null,
        description: tool.description ?? null,
        public_name_default: `${connection.slug}__${tool.name}`,
        upstream_schema: tool.input_schema as object,
      })),
    );
}

function validateVirtualServer(serverId: string): VirtualServerValidation {
  const mappings = virtualMappings.filter(
    (mapping) => mapping.virtual_server_id === serverId,
  );
  const issues: { code: string; message: string }[] = [];
  if (mappings.length === 0)
    issues.push({ code: "empty", message: "no capabilities selected" });
  for (const mapping of mappings) {
    if (mapping.stale_reason)
      issues.push({
        code: "stale_mapping",
        message: `mapping '${mapping.public_name}' is stale`,
      });
  }
  return {
    ok: issues.length === 0,
    issues: issues as never,
    counts: {
      mappings: mappings.length,
      enabled: mappings.filter((mapping) => mapping.enabled).length,
    } as never,
  };
}

function createVirtualCredential(
  server: VirtualServer,
  name: string,
): VirtualCredentialCreated {
  const token = `go_mock_${Math.random().toString(36).slice(2)}${Math.random()
    .toString(36)
    .slice(2)}`;
  const credential: GatewayCredential = {
    id: uid(),
    name: name.trim() || "MCP client",
    token_prefix: token.slice(0, 11),
    expires_at: null,
    last_used_at: null,
    revoked: false,
    created_at: new Date().toISOString(),
  };
  virtualCredentials.unshift(credential);
  virtualCredentialServer.set(credential.id, server.id);
  virtualCredentialSecrets.set(credential.id, token);
  pushEvent({
    action: "virtual_server.credential_created",
    resource_type: "virtual_server",
    resource_id: server.id,
    detail: { credential_id: credential.id },
  });
  return {
    ...credential,
    token,
    setup: {
      mcp_url: `http://localhost:8180/mcp/v/${server.endpoint_identifier}`,
      mcpServers: {
        [server.name]: {
          url: `http://localhost:8180/mcp/v/${server.endpoint_identifier}`,
          headers: { Authorization: `Bearer ${token}` },
        },
      },
    },
  } as VirtualCredentialCreated;
}


interface EventRow {
  action: string;
  resource_type: string | null;
  detail: Record<string, unknown>;
  hours: number;
}

const eventRows: EventRow[] = [
  { action: "user.login", resource_type: null, detail: { method: "google" }, hours: 0.2 },
  {
    action: "tool.invoked",
    resource_type: null,
    detail: { gateway_tool_name: "notion__search", client: "My Claude Key" },
    hours: 0.3,
  },
  {
    action: "connection.tested",
    resource_type: "connection",
    detail: { connection_name: "GitHub", ok: true },
    hours: 3,
  },
  {
    action: "connection.disabled",
    resource_type: "connection",
    detail: { connection_name: "Notion" },
    hours: 5,
  },
  {
    action: "connection.enabled",
    resource_type: "connection",
    detail: { connection_name: "Notion" },
    hours: 5.2,
  },
  { action: "user.login", resource_type: null, detail: { method: "google" }, hours: 6 },
  {
    action: "gateway_credential.created",
    resource_type: "gateway_credential",
    detail: { name: "My Claude Key" },
    hours: 24 * 6,
  },
  {
    action: "capability.refreshed",
    resource_type: "connection",
    detail: { connection_name: "GitHub", tools: toolDefs.github.length },
    hours: 24 * 6 + 1,
  },
  {
    action: "connection.created",
    resource_type: "connection",
    detail: { connection_name: "GitHub" },
    hours: 24 * 7,
  },
  {
    action: "connection.created",
    resource_type: "connection",
    detail: { connection_name: "Notion" },
    hours: 24 * 9,
  },
  { action: "user.login", resource_type: null, detail: { method: "google" }, hours: 24 * 9 },
  {
    action: "capability.refreshed",
    resource_type: "connection",
    detail: { connection_name: "Notion", tools: toolDefs.notion.length },
    hours: 24 * 9 + 0.5,
  },
];

const events: AuditEvent[] = eventRows.map((row, i) => ({
  id: `00${(8000 + i).toString().padStart(4, "0")}-0000-4a00-8000-00000000000${i}`,
  action: row.action,
  resource_type: row.resource_type,
  resource_id: null,
  detail: row.detail as never,
  created_at: hoursAgo(row.hours),
}));

/** AuditEvent.detail is openapi-typed as Record<string, never>; bridge free-form details here. */
function pushEvent(
  event: {
    action: string;
    resource_type?: string | null;
    resource_id?: string | null;
    detail?: Record<string, unknown>;
  },
) {
  events.unshift({
    action: event.action,
    resource_type: event.resource_type ?? null,
    resource_id: event.resource_id ?? null,
    detail: (event.detail ?? {}) as never,
    id: uid(),
    created_at: new Date().toISOString(),
  } as AuditEvent);
}

function ok<T>(result: T): Promise<T> {
  return jitter().then(() => result);
}

const notFound = (what: string) => new ApiError(404, "not_found", `${what} not found`);

const conflict = (msg: string) => new ApiError(409, "conflict", msg);

const badRequest = (msg: string) => new ApiError(400, "validation_error", msg);

function slugify(name: string) {
  return (
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/(^-|-$)/g, "") || "connection"
  );
}

function nextSlug(name: string, selfId?: string): string {
  const base = slugify(name);
  let candidate = base;
  let n = 2;
  while (connections.some((c) => c.slug === candidate && c.id !== selfId)) {
    candidate = `${base}-${n++}`;
  }
  return candidate;
}

function validateInput(body: unknown): ConnectionInput {
  const input = (body ?? {}) as Partial<ConnectionInput>;
  if (!input.display_name?.trim()) throw badRequest("display_name is required");
  if (input.display_name.length > 100)
    throw badRequest("display_name must be 100 characters or fewer");
  if (input.description && input.description.length > 500)
    throw badRequest("description must be 500 characters or fewer");
  if (!input.server_url) throw badRequest("server_url is required");
  try {
    new URL(input.server_url);
  } catch {
    throw badRequest("server_url must be a valid absolute URL");
  }
  if (input.auth_type !== "none" && input.auth_type !== "bearer")
    throw badRequest('auth_type must be "none" or "bearer"');
  if (input.auth_type === "bearer" && !input.credential)
    throw badRequest("credential is required when auth_type is bearer");
  return {
    display_name: input.display_name.trim(),
    description: input.description ?? null,
    server_url: input.server_url,
    auth_type: input.auth_type,
    credential: input.credential ?? null,
  };
}

function testResultFor(input: {
  server_url: string;
  auth_type: string;
  credential?: string | null;
}): TestResult {
  const failure = (code: "invalid_url" | "unsupported_transport" | "auth_failed", message: string): TestResult => ({
    ok: false,
    latency_ms: null,
    server_info: null,
    error: { code, message },
    checked_at: new Date().toISOString(),
  });

  let parsed: URL;
  try {
    parsed = new URL(input.server_url);
  } catch {
    return failure("invalid_url", "The server URL is not a valid absolute URL.");
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return failure(
      "unsupported_transport",
      "Only http and https streamable-HTTP endpoints are supported.",
    );
  }
  if (input.auth_type === "bearer" && !input.credential) {
    return failure(
      "auth_failed",
      "The server rejected the request (401 Unauthorized). Check the bearer token.",
    );
  }
  const host = parsed.hostname;
  const found = connections.find((c) => new URL(c.server_url).hostname === host);
  return {
    ok: true,
    latency_ms: 90 + Math.floor(Math.random() * 240),
    server_info: found
      ? {
          name: host === "mcp.notion.com" ? "Notion MCP" : "GitHub MCP",
          version: host === "mcp.notion.com" ? "1.4.0" : "0.9.2",
          protocol_version: "2025-06-18",
        }
      : { name: "MCP Server", version: "unknown", protocol_version: "2025-06-18" },
    error: null,
    checked_at: new Date().toISOString(),
  };
}

function capabilitiesFor(conn: Conn): CapabilitySnapshot {
  const known = capabilitiesBySlug[slugify(conn.display_name)];
  if (known) {
    return { ...known, connection_id: conn.id, captured_at: new Date().toISOString() };
  }
  return {
    connection_id: conn.id,
    server_info: { name: "MCP Server", version: "unknown", protocol_version: "2025-06-18" },
    tools: toolsOf("generic"),
    captured_at: new Date().toISOString(),
  };
}

type MockInit = {
  body?: unknown;
  query?: Record<string, string | number | null | undefined>;
  signal?: AbortSignal;
};

interface Route {
  method: string;
  match: (segments: string[]) => boolean;
  handle: (segments: string[], init?: MockInit) => Promise<unknown>;
}

function requireConn(id: string): Conn {
  const conn = connections.find((c) => c.id === id);
  if (!conn) throw notFound("Connection");
  return conn;
}

/** Card the openapi `as never` typing from leaking into route handlers. */
function snapTo(conn: Conn): CapabilitySnapshot {
  return capabilitiesFor(conn);
}

const routes: Route[] = [
  /* auth */
  {
    method: "POST",
    match: (s) => s[0] === "auth" && s[1] === "logout",
    handle: () => ok(undefined),
  },

  /* users */
  {
    method: "GET",
    match: (s) => s[0] === "api" && s[1] === "v1" && s[2] === "me",
    handle: () => ok(user),
  },
  {
    method: "DELETE",
    match: (s) =>
      s[0] === "api" && s[1] === "v1" && s[2] === "me" && s[3] === "sessions",
    handle: () => ok(undefined),
  },

  /* connections: validate (before :id) */
  {
    method: "POST",
    match: (s) =>
      s[0] === "api" && s[1] === "v1" && s[2] === "connections" && s[3] === "validate",
    handle: (_s, init) => ok(testResultFor(validateInput(init?.body))),
  },

  /* connections list/create */
  {
    method: "GET",
    match: (s) => s[0] === "api" && s[1] === "v1" && s[2] === "connections",
    handle: () => ok({ items: connections }),
  },
  {
    method: "POST",
    match: (s) => s[0] === "api" && s[1] === "v1" && s[2] === "connections" && s[3] === undefined,
    handle: (_s, init) => {
      const input = validateInput(init?.body);
      const dupe = connections.find(
        (c) => c.display_name.toLowerCase() === input.display_name.toLowerCase(),
      );
      if (dupe)
        throw conflict(`A connection named "${input.display_name}" already exists.`);
      const conn: Conn = {
        id: uid(),
        display_name: input.display_name,
        description: input.description ?? null,
        server_url: input.server_url,
        transport_type: "streamable_http",
        auth_type: input.auth_type,
        status: "active",
        enabled: true,
        slug: nextSlug(input.display_name),
        has_credential: input.auth_type === "bearer",
        credential: input.credential ?? undefined,
        last_connected_at: null,
        last_test_at: null,
        last_test_ok: null,
        created_at: new Date().toISOString(),
        updated_at: new Date().toISOString(),
      };
      connections.push(conn);
      pushEvent({
        action: "connection.created",
        resource_type: "connection",
        resource_id: conn.id,
        detail: { connection_name: conn.display_name },
      });
      return ok(conn);
    },
  },

  /* connections/:id (+ sub-resources) */
  {
    method: "GET",
    match: (s) => s[3] !== undefined && s[4] === undefined,
    handle: (s) => ok(requireConn(s[3])),
  },
  {
    method: "PATCH",
    match: (s) => s[3] !== undefined && s[4] === undefined,
    handle: (s, init) => {
      const conn = requireConn(s[3]);
      const input = validateInput(init?.body);
      if (
        connections.some(
          (c) =>
            c.display_name.toLowerCase() === input.display_name.toLowerCase() &&
            c.id !== conn.id,
        )
      )
        throw conflict(`A connection named "${input.display_name}" already exists.`);
      conn.display_name = input.display_name;
      conn.description = input.description ?? null;
      conn.server_url = input.server_url;
      conn.slug = nextSlug(input.display_name, conn.id);
      if (input.auth_type === "bearer" && input.credential) {
        conn.auth_type = "bearer";
        conn.has_credential = true;
        conn.credential = input.credential;
      }
      conn.updated_at = new Date().toISOString();
      return ok(conn);
    },
  },
  {
    method: "DELETE",
    match: (s) => s[3] !== undefined && s[4] === undefined,
    handle: (s) => {
      const conn = requireConn(s[3]);
      connections.splice(connections.indexOf(conn), 1);
      delete capabilitiesBySlug[conn.slug];
      pushEvent({
        action: "connection.deleted",
        resource_type: "connection",
        resource_id: conn.id,
        detail: { connection_name: conn.display_name },
      });
      return ok(undefined);
    },
  },
  {
    method: "POST",
    match: (s) => s[4] === "enable",
    handle: (s) => {
      const conn = requireConn(s[3]);
      conn.enabled = true;
      conn.status = "active";
      conn.updated_at = new Date().toISOString();
      return ok(conn);
    },
  },
  {
    method: "POST",
    match: (s) => s[4] === "disable",
    handle: (s) => {
      const conn = requireConn(s[3]);
      conn.enabled = false;
      conn.status = "disabled";
      conn.updated_at = new Date().toISOString();
      return ok(conn);
    },
  },
  {
    method: "POST",
    match: (s) => s[4] === "test",
    handle: (s) => {
      const conn = requireConn(s[3]);
      const result = testResultFor(conn);
      conn.last_test_at = result.checked_at;
      conn.last_test_ok = result.ok;
      if (result.ok) conn.last_connected_at = result.checked_at;
      pushEvent({
        action: "connection.tested",
        resource_type: "connection",
        resource_id: conn.id,
        detail: { connection_name: conn.display_name, ok: result.ok },
      });
      return ok(result);
    },
  },
  {
    method: "POST",
    match: (s) => s[4] === "refresh",
    handle: (s) => {
      const conn = requireConn(s[3]);
      const snapshot = snapTo(conn);
      capabilitiesBySlug[conn.slug] = snapshot;
      pushEvent({
        action: "capability.refreshed",
        resource_type: "connection",
        resource_id: conn.id,
        detail: { connection_name: conn.display_name, tools: snapshot.tools.length },
      });
      return ok(snapshot);
    },
  },
  {
    method: "GET",
    match: (s) => s[4] === "capabilities",
    handle: (s) => {
      const conn = requireConn(s[3]);
      return ok(
        capabilitiesBySlug[conn.slug] ?? {
          connection_id: conn.id,
          server_info: null,
          tools: [],
          captured_at: new Date().toISOString(),
        },
      );
    },
  },

  /* gateway credentials */
  {
    method: "GET",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "gateway" &&
      s[3] === "credentials" &&
      s[4] === undefined,
    handle: () => ok({ items: gatewayCredentials }),
  },
  {
    method: "POST",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "gateway" &&
      s[3] === "credentials" &&
      s[4] === undefined,
    handle: (_s, init) => {
      const body = (init?.body ?? {}) as {
        name?: string;
        expires_at?: string | null;
      };
      if (!body.name?.trim()) throw badRequest("name is required");
      if (body.name.length > 100)
        throw badRequest("name must be 100 characters or fewer");
      const token = `go_${[...crypto.getRandomValues(new Uint8Array(16))]
        .map((b) => b.toString(16).padStart(2, "0"))
        .join("")}`;
      const created: GatewayCredential = {
        id: uid(),
        name: body.name.trim(),
        token_prefix: `${token.slice(0, 12)}…`,
        expires_at: body.expires_at ?? null,
        last_used_at: null,
        revoked: false,
        created_at: new Date().toISOString(),
      };
      gatewayCredentials.unshift(created);
      pushEvent({
        action: "gateway_credential.created",
        resource_type: "gateway_credential",
        resource_id: created.id,
        detail: { name: created.name },
      });
      return ok({ ...created, token });
    },
  },
  {
    method: "DELETE",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "gateway" &&
      s[3] === "credentials" &&
      s[4] !== undefined,
    handle: (s) => {
      const cred = gatewayCredentials.find((c) => c.id === s[4]);
      if (!cred) throw notFound("Gateway credential");
      cred.revoked = true;
      pushEvent({
        action: "gateway_credential.revoked",
        resource_type: "gateway_credential",
        resource_id: cred.id,
        detail: { name: cred.name },
      });
      return ok(undefined);
    },
  },

  /* virtual servers */
  {
    method: "GET",
    match: (s) => s[0] === "api" && s[1] === "v1" && s[2] === "virtual-servers" && s.length === 3,
    handle: () => ok({ items: virtualServers.map(decorateVirtualServer) }),
  },
  {
    method: "POST",
    match: (s) => s[0] === "api" && s[1] === "v1" && s[2] === "virtual-servers" && s.length === 3,
    handle: (_s, init) => {
      const body = (init?.body ?? {}) as {
        name?: string;
        description?: string | null;
        slug?: string | null;
      };
      const name = body.name?.trim() ?? "";
      if (!name) throw badRequest("name is required");
      if (name.length > 100) throw badRequest("name must be 100 characters or fewer");
      if (virtualServers.some((server) => server.name === name))
        throw conflict("a virtual server with that name already exists");
      const slug =
        body.slug?.trim() ||
        slugify(name).replace(/-/g, "_").slice(0, 40) ||
        "virtual_server";
      if (virtualServers.some((server) => server.slug === slug))
        throw conflict("a virtual server with that slug already exists");
      const now = new Date().toISOString();
      const server: VirtualServer = {
        id: uid(),
        name,
        description: body.description?.trim() || null,
        slug,
        status: "draft",
        endpoint_identifier: `vs_${Math.random().toString(36).slice(2, 14)}`,
        version: 1,
        created_at: now,
        updated_at: now,
      };
      virtualServers.unshift(server);
      pushEvent({
        action: "virtual_server.created",
        resource_type: "virtual_server",
        resource_id: server.id,
        detail: { slug: server.slug },
      });
      return ok(server);
    },
  },
  {
    method: "GET",
    match: (s) =>
      s[0] === "api" && s[1] === "v1" && s[2] === "virtual-servers" && s.length === 4,
    handle: (s) => ok(decorateVirtualServer(requireVirtualServer(s[3]))),
  },
  {
    method: "PATCH",
    match: (s) =>
      s[0] === "api" && s[1] === "v1" && s[2] === "virtual-servers" && s.length === 4,
    handle: (s, init) => {
      const server = requireVirtualServer(s[3]);
      const body = (init?.body ?? {}) as {
        name?: string | null;
        description?: string | null;
        slug?: string | null;
      };
      if (body.name !== undefined && !body.name?.trim())
        throw badRequest("name must not be empty");
      if (body.name && body.name !== server.name) {
        if (virtualServers.some((row) => row.name === body.name && row.id !== server.id))
          throw conflict("a virtual server with that name already exists");
        server.name = body.name.trim();
      }
      if (body.description !== undefined) server.description = body.description;
      if (body.slug) {
        if (virtualServers.some((row) => row.slug === body.slug && row.id !== server.id))
          throw conflict("a virtual server with that slug already exists");
        server.slug = body.slug;
      }
      server.version += 1;
      server.updated_at = new Date().toISOString();
      pushEvent({
        action: "virtual_server.updated",
        resource_type: "virtual_server",
        resource_id: server.id,
      });
      return ok(server);
    },
  },
  {
    method: "DELETE",
    match: (s) =>
      s[0] === "api" && s[1] === "v1" && s[2] === "virtual-servers" && s.length === 4,
    handle: (s) => {
      const server = requireVirtualServer(s[3]);
      const index = virtualServers.findIndex((row) => row.id === server.id);
      if (index >= 0) virtualServers.splice(index, 1);
      for (let i = virtualMappings.length - 1; i >= 0; i -= 1) {
        if (virtualMappings[i].virtual_server_id === server.id)
          virtualMappings.splice(i, 1);
      }
      for (let i = virtualCredentials.length - 1; i >= 0; i -= 1) {
        if (virtualCredentialServer.get(virtualCredentials[i].id) === server.id) {
          virtualCredentialSecrets.delete(virtualCredentials[i].id);
          virtualCredentialServer.delete(virtualCredentials[i].id);
          virtualCredentials.splice(i, 1);
        }
      }
      pushEvent({
        action: "virtual_server.deleted",
        resource_type: "virtual_server",
        resource_id: server.id,
      });
      return ok(undefined);
    },
  },
  {
    method: "POST",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "activate",
    handle: (s) => {
      const server = requireVirtualServer(s[3]);
      const validation = validateVirtualServer(server.id);
      if (!validation.ok) throw badRequest("activation blocked by configuration issues");
      server.status = "active";
      server.updated_at = new Date().toISOString();
      pushEvent({
        action: "virtual_server.activated",
        resource_type: "virtual_server",
        resource_id: server.id,
        detail: { version: server.version },
      });
      return ok(server);
    },
  },
  {
    method: "POST",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "disable",
    handle: (s) => {
      const server = requireVirtualServer(s[3]);
      server.status = "disabled";
      server.updated_at = new Date().toISOString();
      pushEvent({
        action: "virtual_server.disabled",
        resource_type: "virtual_server",
        resource_id: server.id,
      });
      return ok(server);
    },
  },
  {
    method: "GET",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "eligible-capabilities",
    handle: (s, init) => {
      requireVirtualServer(s[3]);
      const connectionId = init?.query?.connection_id;
      const search = String(init?.query?.search ?? "").trim().toLowerCase();
      const items = eligibleForVirtualServer()
        .filter((item) => !connectionId || item.connection_id === connectionId)
        .filter(
          (item) =>
            !search ||
            item.upstream_name.toLowerCase().includes(search) ||
            item.connection_name.toLowerCase().includes(search) ||
            (item.description ?? "").toLowerCase().includes(search),
        );
      return ok({ items });
    },
  },
  {
    method: "GET",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "mappings",
    handle: (s) => {
      requireVirtualServer(s[3]);
      return ok({
        items: virtualMappings.filter(
          (mapping) => mapping.virtual_server_id === s[3],
        ),
      });
    },
  },
  {
    method: "POST",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "mappings",
    handle: (s, init) => {
      const server = requireVirtualServer(s[3]);
      const body = (init?.body ?? {}) as {
        connection_id?: string;
        upstream_name?: string;
        public_name?: string | null;
        requires_confirmation?: boolean | null;
        timeout_ms?: number | null;
      };
      const connection = connections.find((row) => row.id === body.connection_id);
      if (!connection) throw notFound("Connection");
      if (!body.upstream_name) throw badRequest("upstream_name is required");
      const alias =
        body.public_name?.trim() || `${connection.slug}__${body.upstream_name}`;
      if (
        virtualMappings.some(
          (mapping) =>
            mapping.virtual_server_id === server.id &&
            mapping.public_name === alias,
        )
      )
        throw conflict("a capability with that public name already exists");
      const now = new Date().toISOString();
      const mapping: VirtualServerMapping = {
        id: uid(),
        virtual_server_id: server.id,
        connection_id: connection.id,
        connection_name: connection.display_name,
        connection_slug: connection.slug,
        capability_kind: "tool",
        upstream_name: body.upstream_name,
        public_name: alias,
        enabled: true,
        requires_confirmation: Boolean(body.requires_confirmation),
        timeout_ms: body.timeout_ms ?? null,
        maximum_request_bytes: null,
        maximum_response_bytes: null,
        stale: false,
        stale_reason: null,
        accepted_schema_fingerprint: "mock-accepted",
        current_schema_fingerprint: "mock-accepted",
        created_at: now,
        updated_at: now,
      };
      virtualMappings.push(mapping);
      pushEvent({
        action: "virtual_server.mapping_added",
        resource_type: "virtual_server_mapping",
        resource_id: mapping.id,
        detail: {
          virtual_server_id: server.id,
          public_name: mapping.public_name,
        },
      });
      return ok(mapping);
    },
  },
  {
    method: "PATCH",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 6 &&
      s[4] === "mappings",
    handle: (s, init) => {
      const mapping = requireMapping(s[3], s[5]);
      const body = (init?.body ?? {}) as {
        public_name?: string | null;
        enabled?: boolean | null;
        requires_confirmation?: boolean | null;
        timeout_ms?: number | null;
        maximum_request_bytes?: number | null;
        maximum_response_bytes?: number | null;
        accept_schema_change?: boolean | null;
      };
      if (body.public_name) {
        if (
          virtualMappings.some(
            (row) =>
              row.virtual_server_id === mapping.virtual_server_id &&
              row.public_name === body.public_name &&
              row.id !== mapping.id,
          )
        )
          throw conflict("a capability with that public name already exists");
        mapping.public_name = body.public_name;
      }
      if (body.enabled !== undefined && body.enabled !== null)
        mapping.enabled = body.enabled;
      if (
        body.requires_confirmation !== undefined &&
        body.requires_confirmation !== null
      )
        mapping.requires_confirmation = body.requires_confirmation;
      if (body.timeout_ms !== undefined) mapping.timeout_ms = body.timeout_ms;
      if (body.maximum_request_bytes !== undefined)
        mapping.maximum_request_bytes = body.maximum_request_bytes;
      if (body.maximum_response_bytes !== undefined)
        mapping.maximum_response_bytes = body.maximum_response_bytes;
      if (body.accept_schema_change) {
        mapping.accepted_schema_fingerprint = mapping.current_schema_fingerprint;
        mapping.stale = false;
        mapping.stale_reason = null;
      }
      mapping.updated_at = new Date().toISOString();
      pushEvent({
        action: "virtual_server.mapping_updated",
        resource_type: "virtual_server_mapping",
        resource_id: mapping.id,
        detail: { virtual_server_id: mapping.virtual_server_id },
      });
      return ok(mapping);
    },
  },
  {
    method: "DELETE",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 6 &&
      s[4] === "mappings",
    handle: (s) => {
      requireMapping(s[3], s[5]);
      const index = virtualMappings.findIndex((row) => row.id === s[5]);
      if (index >= 0) virtualMappings.splice(index, 1);
      pushEvent({
        action: "virtual_server.mapping_removed",
        resource_type: "virtual_server_mapping",
        resource_id: s[5],
        detail: { virtual_server_id: s[3] },
      });
      return ok(undefined);
    },
  },
  {
    method: "POST",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "validate",
    handle: (s) => {
      requireVirtualServer(s[3]);
      return ok(validateVirtualServer(s[3]));
    },
  },
  {
    method: "GET",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "health",
    handle: (s) => {
      const server = requireVirtualServer(s[3]);
      const mappings = virtualMappings.filter(
        (mapping) => mapping.virtual_server_id === server.id,
      );
      const connectionIds = [...new Set(mappings.map((mapping) => mapping.connection_id))];
      const stale = mappings.filter((mapping) => mapping.stale_reason).length;
      const disabled = mappings.filter((mapping) => !mapping.enabled).length;
      const connectionsHealth = connectionIds.map((id) => {
        const connection = connections.find((row) => row.id === id);
        return {
          connection_id: id,
          display_name: connection?.display_name ?? "connection",
          enabled: Boolean(connection?.enabled),
          last_test_ok: connection?.last_test_ok ?? null,
          last_test_at: connection?.last_test_at ?? null,
          reachable: null,
        };
      });
      const status =
        server.status === "draft"
          ? "draft"
          : server.status === "disabled"
            ? "disabled"
            : stale > 0 || disabled > 0 || connectionsHealth.some((row) => !row.enabled)
              ? "degraded"
              : "healthy";
      return ok({
        status,
        connections: connectionsHealth,
        stale_mappings: stale,
        disabled_mappings: disabled,
      });
    },
  },
  {
    method: "GET",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "credentials",
    handle: (s) => {
      requireVirtualServer(s[3]);
      return ok({
        items: virtualCredentials.filter(
          (credential) => virtualCredentialServer.get(credential.id) === s[3],
        ),
      });
    },
  },
  {
    method: "POST",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 5 &&
      s[4] === "credentials",
    handle: (s, init) => {
      const server = requireVirtualServer(s[3]);
      const body = (init?.body ?? {}) as { name?: string };
      return ok(createVirtualCredential(server, body.name ?? ""));
    },
  },
  {
    method: "DELETE",
    match: (s) =>
      s[0] === "api" &&
      s[1] === "v1" &&
      s[2] === "virtual-servers" &&
      s.length === 6 &&
      s[4] === "credentials",
    handle: (s) => {
      requireVirtualServer(s[3]);
      const credential = virtualCredentials.find(
        (row) =>
          row.id === s[5] && virtualCredentialServer.get(row.id) === s[3],
      );
      if (!credential) throw notFound("Credential");
      credential.revoked = true;
      pushEvent({
        action: "virtual_server.credential_revoked",
        resource_type: "virtual_server",
        resource_id: s[3],
        detail: { credential_id: credential.id },
      });
      return ok(undefined);
    },
  },

  /* aggregated tools */
  {
    method: "GET",
    match: (s) => s[0] === "api" && s[1] === "v1" && s[2] === "tools",
    handle: () => {
      const items: NamespacedTool[] = connections.flatMap((conn) => {
        if (!conn.enabled) return [];
        return (capabilitiesBySlug[conn.slug]?.tools ?? []).map((t) => ({
          gateway_tool_name: `${conn.slug}__${t.name}`,
          connection_id: conn.id,
          connection_slug: conn.slug,
          connection_name: conn.display_name,
          tool_name: t.name,
          title: t.title ?? null,
          description: t.description,
          input_schema: t.input_schema,
        }));
      });
      return ok({ items });
    },
  },

  /* activity */
  {
    method: "GET",
    match: (s) => s[0] === "api" && s[1] === "v1" && s[2] === "activity",
    handle: (_s, init) => {
      const limit = Math.min(Number(init?.query?.limit ?? 50), 100) || 50;
      const offset = Number(init?.query?.cursor ?? 0) || 0;
      const page = events.slice(offset, offset + limit);
      const hasMore = offset + limit < events.length;
      return ok({
        items: page,
        next_cursor: hasMore ? String(offset + limit) : null,
      });
    },
  },
];

export async function mockRequest<T>(
  method: string,
  rawPath: string,
  init?: MockInit,
): Promise<T> {
  const segments = rawPath
    .replace(/^\//, "")
    .split("/")
    .filter(Boolean);
  for (const route of routes) {
    if (route.method === method && route.match(segments)) {
      return route.handle(segments, init) as Promise<T>;
    }
  }
  throw notFound("Endpoint");
}
