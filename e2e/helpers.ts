import { readFileSync } from "node:fs";
import type { APIRequestContext, APIResponse } from "@playwright/test";

export type { APIRequestContext, APIResponse };
import { test as base, expect } from "@playwright/test";

export const WEB_BASE = process.env.E2E_WEB_BASE ?? "http://127.0.0.1:4300";
export const SERVER_BASE = process.env.E2E_MCP_BASE ?? "http://127.0.0.1:8180";

export const SESSION_COOKIE = "go_session";
const SMOKE_TOKEN_FILE = "/tmp/smoke_session_token";

/** True when the stack's web app is answering on :3000. */
export async function webIsUp(): Promise<boolean> {
  try {
    const res = await fetch(`${WEB_BASE}/login`, { redirect: "manual" });
    return res.status > 0;
  } catch {
    return false;
  }
}

/**
 * Raw session token for the smoke-test user (feryadialoi@gmail.com).
 * Real sign-in is Google OIDC and cannot be automated, so tests authenticate
 * by injecting an `go_session` cookie. Override with
 * GATEOS_E2E_SESSION_TOKEN.
 */
export function sessionToken(): string | null {
  const fromEnv = process.env.GATEOS_E2E_SESSION_TOKEN;
  if (fromEnv && fromEnv.trim().length > 0) return fromEnv.trim();
  try {
    const fromFile = readFileSync(SMOKE_TOKEN_FILE, "utf8").trim();
    return fromFile.length > 0 ? fromFile : null;
  } catch {
    return null;
  }
}

export const test = base;

// Minimal structural type: only what makeAuthedContext needs.
interface ApiPlaywright {
  request: {
    newContext(options: {
      baseURL?: string;
      extraHTTPHeaders?: Record<string, string>;
    }): Promise<APIRequestContext>;
  };
}

/**
 * Fresh authenticated APIRequestContext (or null after reporting a reason).
 * Auth is at the HTTP level via the go_session cookie header; API-level calls
 * go through the web app proxy at :3000 (browser CORS blocks direct :8080
 * fetches, so the request fixture is the right vehicle).
 */
export async function makeAuthedContext(
  playwright: ApiPlaywright,
  skip: (reason: string) => void,
): Promise<APIRequestContext | null> {
  const token = sessionToken();
  if (!token) {
    skip("no session token: set GATEOS_E2E_SESSION_TOKEN or place a raw token in /tmp/smoke_session_token");
    return null;
  }
  if (!(await webIsUp())) {
    skip("web app not reachable at http://127.0.0.1:4300 — is the stack running?");
    return null;
  }
  return playwright.request.newContext({
    baseURL: WEB_BASE,
    // Authenticated at the HTTP level via the session cookie header.
    extraHTTPHeaders: { accept: "application/json", cookie: `${SESSION_COOKIE}=${token}` },
  });
}

export { expect };

export interface Connection {
  id: string;
  display_name?: string;
  [key: string]: unknown;
}

export interface GatewayCredential {
  id: string;
  name: string;
  /** Only present on creation, never on list. */
  token?: string;
  revoked?: boolean;
  [key: string]: unknown;
}

const CONNECTION_BASE = {
  description: "created by e2e suite — safe to delete",
  auth_type: "none",
};

/** POST /api/v1/connections with a unique e2e- name. */
export async function createConnection(
  api: APIRequestContext,
  name: string,
  serverUrl: string,
): Promise<Connection> {
  const res = await api.post("/api/v1/connections", {
    data: { ...CONNECTION_BASE, display_name: name, server_url: serverUrl },
  });
  expect(res.status()).toBe(201);
  return (await res.json()) as Connection;
}

export async function deleteConnection(api: APIRequestContext, id: string): Promise<void> {
  const res = await api.delete(`/api/v1/connections/${id}`);
  expect.soft(res.status()).toBe(204);
}

/** POST /api/v1/gateway/credentials — capture the raw token returned once. */
export async function createCredential(
  api: APIRequestContext,
  name: string,
): Promise<{ credential: GatewayCredential; rawToken: string }> {
  const res = await api.post("/api/v1/gateway/credentials", { data: { name } });
  expect(res.status()).toBe(201);
  const body = (await res.json()) as GatewayCredential;
  expect(body.token, "credential creation response must contain the raw token exactly once").toBeTruthy();
  const rawToken = body.token as string;
  delete body.token; // never leak it into fixtures/assertion messages
  return { credential: body, rawToken };
}

export async function revokeCredential(api: APIRequestContext, id: string): Promise<void> {
  const res = await api.delete(`/api/v1/gateway/credentials/${id}`);
  // 404 = already revoked (revoke is idempotent); verify callers care elsewhere.
  expect.soft([204, 404]).toContain(res.status());
}

// ---------------------------------------------------------------------------
// MCP gateway protocol (JSON-RPC 2.0 over HTTP at :8080/mcp)
// ---------------------------------------------------------------------------

interface JsonRpcResponse {
  jsonrpc: string;
  id?: number | string | null;
  result?: Record<string, unknown>;
  error?: { code: number; message: string };
}

export interface McpSession {
  sessionId: string | null;
}

/** POST initialize; captures the Mcp-Session-Id response header. */
export async function mcpInitialize(
  base: APIRequestContext,
  gatewayToken: string,
): Promise<{ status: number; sessionId: string | null; body: JsonRpcResponse }> {
  const res = await base
    .post(`${SERVER_BASE}/mcp`, {
      headers: { authorization: `Bearer ${gatewayToken}` },
      data: {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: {
          protocolVersion: "2025-06-18",
          capabilities: {},
          clientInfo: { name: "gateos-e2e", version: "1.0.0" },
        },
      },
    })
    .catch((err: unknown) => {
      throw new Error(`POST ${SERVER_BASE}/mcp failed: ${String(err)}`);
    });
  const sessionId = res.headers()["mcp-session-id"] ?? null;
  let body: JsonRpcResponse;
  try {
    body = (await res.json()) as JsonRpcResponse;
  } catch {
    body = { jsonrpc: "2.0", id: 1 };
  }
  return { status: res.status(), sessionId, body };
}

export async function mcpRpc(
  base: APIRequestContext,
  gatewayToken: string,
  sessionId: string | null,
  id: number,
  method: string,
  params?: Record<string, unknown>,
): Promise<APIResponse & { parsed(): Promise<JsonRpcResponse> }> {
  const res = await base.post(`${SERVER_BASE}/mcp`, {
    headers: {
      authorization: `Bearer ${gatewayToken}`,
      ...(sessionId ? { "mcp-session-id": sessionId } : {}),
    },
    data: { jsonrpc: "2.0", id, method, params: params ?? {} },
  });
  const parsed = async (): Promise<JsonRpcResponse> => {
    try {
      return (await res.json()) as JsonRpcResponse;
    } catch {
      return { jsonrpc: "2.0", id };
    }
  };
  return Object.assign(res, { parsed });
}

/** First tool name from tools/list, e.g. notion-972ca7__search. */
export async function firstToolName(
  base: APIRequestContext,
  gatewayToken: string,
  sessionId: string | null,
): Promise<{ name: string | null; status: number }> {
  const res = await mcpRpc(base, gatewayToken, sessionId, 2, "tools/list");
  const body = await res.parsed();
  const tools = (body.result?.tools as Array<{ name: string }> | undefined) ?? [];
  return { name: tools[0]?.name ?? null, status: res.status() };
}

/** Name prefix required of every resource this suite creates or deletes. */
export function e2eName(label: string): string {
  return `e2e-${label}-${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
}

/**
 * Delete every non-protected connection/credential named `e2e-*` for the
 * smoke user. Safety: NEVER touches resources outside the `e2e-` prefix and
 * auto-skips the protected app `opencode`, connections `notion`
 * and `feryadi-dev-cloudflare`.
 */
export async function cleanupLeftovers(api: APIRequestContext): Promise<void> {
  const PROTECTED_CONNECTIONS = new Set(["opencode", "notion", "feryadi-dev-cloudflare"]);
  const conns = await api.get("/api/v1/connections");
  if (conns.ok()) {
    const items = ((await conns.json()) as { items?: Connection[] }).items ?? [];
    for (const c of items) {
      const name = String(c.display_name ?? c.name ?? "");
      const id = String(c.id ?? "");
      if (!id || !name.startsWith("e2e-") || PROTECTED_CONNECTIONS.has(name)) continue;
      await api.delete(`/api/v1/connections/${id}`).catch(() => undefined);
    }
  }
  const creds = await api.get("/api/v1/gateway/credentials");
  if (creds.ok()) {
    const items = ((await creds.json()) as { items?: GatewayCredential[] }).items ?? [];
    for (const c of items) {
      const id = String(c.id ?? "");
      const name = c.name ?? "";
      const revoked = c.revoked === true;
      // The app `opencode` has a protected credential; skip it unconditionally.
      if (!id || revoked || name.startsWith("opencode") || !name.startsWith("e2e-")) continue;
      await api.delete(`/api/v1/gateway/credentials/${id}`).catch(() => undefined);
    }
  }
}
