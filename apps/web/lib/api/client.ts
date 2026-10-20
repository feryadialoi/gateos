import type {
  AuditEvent,
  ConnectedAppConsent,
  ConnectedAppInfo,
  Connection,
  ConnectionInput,
  CapabilitySnapshot,
  EligibleCapability,
  GatewayCredential,
  GatewayCredentialCreated,
  NamespacedTool,
  TestResult,
  User,
  VirtualCredentialCreated,
  VirtualMappingInput,
  VirtualMappingUpdate,
  VirtualServer,
  VirtualServerHealth,
  VirtualServerInput,
  VirtualServerMapping,
  VirtualServerUpdate,
  VirtualServerValidation,
} from "@/lib/api/types";

/** True when the app is running against the in-memory contract mock. */
export const mockMode = process.env.NEXT_PUBLIC_USE_MOCKS === "true";

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
  }
}

type RequestInit = {
  body?: unknown;
  query?: Record<string, string | number | null | undefined>;
  headers?: Record<string, string>;
  signal?: AbortSignal;
};

function buildUrl(
  path: string,
  query?: Record<string, string | number | null | undefined>,
) {
  if (!query) return path;
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value !== null && value !== undefined) params.set(key, String(value));
  }
  const qs = params.toString();
  return qs ? `${path}?${qs}` : path;
}

function toHttpError(status: number, payload: unknown): ApiError {
  const detail = (payload as { error?: { code?: string; message?: string } })
    ?.error;
  if (detail?.code && detail?.message) {
    return new ApiError(status, detail.code, detail.message);
  }
  return new ApiError(status, "internal_error", `Request failed (${status})`);
}

/**
 * Thin typed fetch wrapper. All server access funnels through here.
 * Base URL is "" — Next.js rewrites proxy /api/v1 and /auth to the backend.
 * When NEXT_PUBLIC_USE_MOCKS=true, requests resolve against the mock instead.
 */
export async function request<T>(
  method: "GET" | "POST" | "PATCH" | "DELETE",
  path: string,
  init?: RequestInit,
): Promise<T> {
  if (mockMode) {
    const { mockRequest } = await import("@/lib/api/mock");
    return mockRequest<T>(method, path, init);
  }

  const res = await fetch(buildUrl(path, init?.query), {
    method,
    headers: {
      ...(init?.body !== undefined ? { "Content-Type": "application/json" } : {}),
      ...init?.headers,
    },
    body: init?.body !== undefined ? JSON.stringify(init.body) : undefined,
    signal: init?.signal,
    credentials: "same-origin",
  });

  if (res.status === 204) return undefined as T;

  let payload: unknown = null;
  const contentType = res.headers.get("content-type");
  if (contentType?.includes("application/json")) {
    payload = await res.json().catch(() => null);
  }

  if (!res.ok) throw toHttpError(res.status, payload);
  return payload as T;
}

/** UUID path parameter guard — the contract types ids as uuid strings. */
function assertId(id: string, label: string): string {
  if (!id) throw new Error(`${label} is required`);
  return encodeURIComponent(id);
}

export const api = {
  /* --- auth --- */
  logout: () => request<void>("POST", "/auth/logout"),

  /* --- users --- */
  getMe: () => request<User>("GET", "/api/v1/me"),
  revokeAllSessions: () => request<void>("DELETE", "/api/v1/me/sessions"),

  /* --- connections --- */
  listConnections: () =>
    request<{ items: Connection[] }>("GET", "/api/v1/connections").then(
      (r) => r.items,
    ),
  createConnection: (input: ConnectionInput) =>
    request<Connection>("POST", "/api/v1/connections", { body: input }),
  getConnection: (id: string) =>
    request<Connection>("GET", `/api/v1/connections/${assertId(id, "connection id")}`),
  updateConnection: (id: string, input: ConnectionInput) =>
    request<Connection>("PATCH", `/api/v1/connections/${assertId(id, "connection id")}`, {
      body: input,
    }),
  deleteConnection: (id: string) =>
    request<void>("DELETE", `/api/v1/connections/${assertId(id, "connection id")}`),
  enableConnection: (id: string) =>
    request<Connection>(
      "POST",
      `/api/v1/connections/${assertId(id, "connection id")}/enable`,
    ),
  disableConnection: (id: string) =>
    request<Connection>(
      "POST",
      `/api/v1/connections/${assertId(id, "connection id")}/disable`,
    ),
  startAuthorization: (id: string) =>
    request<{ authorization_url: string; provider: string; scope: string }>(
      "POST",
      `/api/v1/connections/${id}/authorize`,
    ),

  /* --- SSO consent for client apps --- */
  getConnectedAppInfo: (id: string) =>
    request<ConnectedAppConsent>("GET", `/api/v1/client-apps/${id}`),
  approveConnectedApp: (id: string, virtualServerId?: string | null) =>
    request<{ redirect_url: string }>("POST", `/api/v1/client-apps/${id}/approve`, {
      body: virtualServerId ? { virtual_server_id: virtualServerId } : undefined,
    }),

  /* --- connected apps (SSO OAuth grants) --- */
  listConnectedApps: () =>
    request<{ items: ConnectedAppInfo[] }>("GET", "/api/v1/client-apps").then(
      (r) => r.items,
    ),
  revokeConnectedApp: (id: string) =>
    request<void>("DELETE", `/api/v1/client-apps/${id}`),

  testConnection: (id: string) =>
    request<TestResult>(
      "POST",
      `/api/v1/connections/${assertId(id, "connection id")}/test`,
    ),
  refreshConnection: (id: string) =>
    request<CapabilitySnapshot>(
      "POST",
      `/api/v1/connections/${assertId(id, "connection id")}/refresh`,
    ),
  getConnectionCapabilities: (id: string) =>
    request<CapabilitySnapshot>(
      "GET",
      `/api/v1/connections/${assertId(id, "connection id")}/capabilities`,
    ),
  validateConnection: (input: ConnectionInput) =>
    request<TestResult>("POST", "/api/v1/connections/validate", { body: input }),

  /* --- gateway credentials --- */
  listGatewayCredentials: () =>
    request<{ items: GatewayCredential[] }>(
      "GET",
      "/api/v1/gateway/credentials",
    ).then((r) => r.items),
  createGatewayCredential: (input: {
    name: string;
    expires_at?: string | null;
  }) =>
    request<GatewayCredentialCreated>(
      "POST",
      "/api/v1/gateway/credentials",
      { body: input },
    ),
  revokeGatewayCredential: (id: string) =>
    request<void>(
      "DELETE",
      `/api/v1/gateway/credentials/${assertId(id, "gateway credential id")}`,
    ),

  /* --- tools --- */
  listTools: () =>
    request<{ items: NamespacedTool[] }>("GET", "/api/v1/tools").then(
      (r) => r.items,
    ),

  /* --- virtual servers --- */
  listVirtualServers: () =>
    request<{ items: VirtualServer[] }>("GET", "/api/v1/virtual-servers").then(
      (r) => r.items,
    ),
  createVirtualServer: (input: VirtualServerInput) =>
    request<VirtualServer>("POST", "/api/v1/virtual-servers", { body: input }),
  getVirtualServer: (id: string) =>
    request<VirtualServer>(
      "GET",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}`,
    ),
  updateVirtualServer: (id: string, version: number, input: VirtualServerUpdate) =>
    request<VirtualServer>(
      "PATCH",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}`,
      { body: input, headers: { "If-Match": String(version) } },
    ),
  deleteVirtualServer: (id: string) =>
    request<void>(
      "DELETE",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}`,
    ),
  activateVirtualServer: (id: string) =>
    request<VirtualServer>(
      "POST",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/activate`,
    ),
  disableVirtualServer: (id: string) =>
    request<VirtualServer>(
      "POST",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/disable`,
    ),
  validateVirtualServer: (id: string) =>
    request<VirtualServerValidation>(
      "POST",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/validate`,
    ),
  getVirtualServerHealth: (id: string) =>
    request<VirtualServerHealth>(
      "GET",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/health`,
    ),
  listEligibleCapabilities: (
    id: string,
    query: { connection_id?: string; search?: string } = {},
  ) =>
    request<{ items: EligibleCapability[] }>(
      "GET",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/eligible-capabilities`,
      { query },
    ).then((r) => r.items),
  listVirtualMappings: (id: string) =>
    request<{ items: VirtualServerMapping[] }>(
      "GET",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/mappings`,
    ).then((r) => r.items),
  addVirtualMapping: (id: string, input: VirtualMappingInput) =>
    request<VirtualServerMapping>(
      "POST",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/mappings`,
      { body: input },
    ),
  updateVirtualMapping: (
    id: string,
    mappingId: string,
    input: VirtualMappingUpdate,
  ) =>
    request<VirtualServerMapping>(
      "PATCH",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/mappings/${assertId(mappingId, "mapping id")}`,
      { body: input },
    ),
  removeVirtualMapping: (id: string, mappingId: string) =>
    request<void>(
      "DELETE",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/mappings/${assertId(mappingId, "mapping id")}`,
    ),
  listVirtualCredentials: (id: string) =>
    request<{ items: GatewayCredential[] }>(
      "GET",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/credentials`,
    ).then((r) => r.items),
  createVirtualCredential: (id: string, input: { name: string }) =>
    request<VirtualCredentialCreated>(
      "POST",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/credentials`,
      { body: input },
    ),
  revokeVirtualCredential: (id: string, credentialId: string) =>
    request<void>(
      "DELETE",
      `/api/v1/virtual-servers/${assertId(id, "virtual server id")}/credentials/${assertId(credentialId, "credential id")}`,
    ),

  /* --- activity --- */
  listActivity: (query: { limit?: number; cursor?: string | null } = {}) =>
    request<{ items: AuditEvent[]; next_cursor: string | null }>(
      "GET",
      "/api/v1/activity",
      { query },
    ),
};
