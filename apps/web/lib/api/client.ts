import type {
  AuditEvent,
  ConnectedAppConsent,
  ConnectedAppInfo,
  Connection,
  ConnectionInput,
  CapabilitySnapshot,
  GatewayCredential,
  GatewayCredentialCreated,
  GatewaySettings,
  NamespacedTool,
  TestResult,
  User,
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
  method: "GET" | "POST" | "PUT" | "PATCH" | "DELETE",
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
  getGatewaySettings: () =>
    request<GatewaySettings>("GET", "/api/v1/me/gateway-settings"),
  updateGatewaySettings: (input: GatewaySettings) =>
    request<GatewaySettings>("PUT", "/api/v1/me/gateway-settings", { body: input }),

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
  approveConnectedApp: (id: string) =>
    request<{ redirect_url: string }>("POST", `/api/v1/client-apps/${id}/approve`),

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

  /* --- activity --- */
  listActivity: (query: { limit?: number; cursor?: string | null } = {}) =>
    request<{ items: AuditEvent[]; next_cursor: string | null }>(
      "GET",
      "/api/v1/activity",
      { query },
    ),
};
