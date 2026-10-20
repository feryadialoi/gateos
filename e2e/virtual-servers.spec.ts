/**
 * Virtual MCP servers e2e (ADR-0007). API-level, like the rest of this suite:
 * browser sign-in is Google OIDC and cannot be automated, so the smoke user's
 * session cookie is injected (see helpers.makeAuthedContext).
 *
 * Requires the stack (web :4300 proxying the API, server :8180) plus Python 3
 * for the controlled upstream fixtures. skips cleanly when unavailable.
 */
import { spawn } from "node:child_process";
import path from "node:path";

import { expect, makeAuthedContext, test, e2eName } from "./helpers";
import type { APIRequestContext } from "./helpers";

const API = process.env.E2E_WEB_BASE ?? "http://localhost:4300";
const MCP = process.env.E2E_MCP_BASE ?? "http://localhost:8180";
const BASIC_PORT = 19631;
const SHARED_PORT = 19632;
const DRIFT_PORT = 19633;

const children: ReturnType<typeof spawn>[] = [];
const createdServers: string[] = [];
const createdConnections: string[] = [];

async function maybeSpawn(port: number, mode: string): Promise<void> {
  const up = await fetch(`http://127.0.0.1:${port}/healthz`)
    .then((res) => res.ok)
    .catch(() => false);
  if (up) return;
  const script = path.resolve(process.cwd(), "../scripts/test-virtual-upstream.py");
  const child = spawn("python3", [script, String(port), mode], {
    stdio: "ignore",
  });
  children.push(child);
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const ready = await fetch(`http://127.0.0.1:${port}/healthz`)
      .then((res) => res.ok)
      .catch(() => false);
    if (ready) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`fixture ${mode}:${port} did not start`);
}

async function j<T>(res: { ok(): boolean; status(): number; json(): Promise<unknown> }, what: string): Promise<T> {
  if (!res.ok()) {
    throw new Error(`${what} failed with ${res.status()}: ${JSON.stringify(await res.json().catch(() => null))}`);
  }
  return (await res.json()) as T;
}

async function createConnection(
  api: APIRequestContext,
  label: string,
  port: number,
): Promise<string> {
  const name = e2eName(label);
  const res = await api.post(`${API}/api/v1/connections`, {
    data: {
      display_name: name,
      description: "created by virtual-servers e2e — safe to delete",
      server_url: `http://127.0.0.1:${port}/mcp`,
      auth_type: "none",
    },
  });
  const connection = await j<{ id: string }>(res, "connection create");
  createdConnections.push(connection.id);
  const tested = await api.post(`${API}/api/v1/connections/${connection.id}/test`);
  expect(tested.ok(), "upstream must be reachable").toBeTruthy();
  return connection.id;
}

async function createServer(
  api: APIRequestContext,
  label: string,
): Promise<{ id: string; endpoint: string; name: string }> {
  const name = e2eName(label);
  const res = await api.post(`${API}/api/v1/virtual-servers`, {
    data: { name, description: "created by virtual-servers e2e" },
  });
  const server = await j<{ id: string; endpoint_identifier: string; name: string }>(
    res,
    "virtual server create",
  );
  createdServers.push(server.id);
  return { id: server.id, endpoint: server.endpoint_identifier, name: server.name };
}

async function addMapping(
  api: APIRequestContext,
  serverId: string,
  connectionId: string,
  upstreamName: string,
  publicName?: string,
) {
  const res = await api.post(`${API}/api/v1/virtual-servers/${serverId}/mappings`, {
    data: {
      connection_id: connectionId,
      upstream_name: upstreamName,
      public_name: publicName ?? null,
    },
  });
  return j<{ id: string; public_name: string }>(res, "mapping add");
}

async function mapList(api: APIRequestContext, serverId: string) {
  const res = await api.get(`${API}/api/v1/virtual-servers/${serverId}/mappings`);
  return j<{ items: Array<{ id: string; public_name: string; stale_reason: string | null }> }>(
    res,
    "mapping list",
  );
}

async function mcp(
  token: string,
  session: string | null,
  body: unknown,
  path = "/mcp",
) {
  const res = await fetch(`${MCP}${path}`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      authorization: `Bearer ${token}`,
      ...(session ? { "mcp-session-id": session } : {}),
    },
    body: JSON.stringify(body),
  });
  const sessionId = res.headers.get("mcp-session-id");
  const payload = (await res.json().catch(() => ({}))) as Record<string, unknown>;
  return { status: res.status, sessionId, payload };
}

test.afterAll(async () => {
  for (const child of children) child.kill();
});

test.describe("virtual servers", () => {
  let api: APIRequestContext | null = null;

  test.beforeAll(async ({ playwright }, testInfo) => {
    api = await makeAuthedContext(playwright, (reason) => testInfo.skip(true, reason));
  });

  test.afterEach(async () => {
    if (!api) return;
    for (const id of createdServers.splice(0)) {
      await api.delete(`${API}/api/v1/virtual-servers/${id}`).catch(() => undefined);
    }
    for (const id of createdConnections.splice(0)) {
      await api.delete(`${API}/api/v1/connections/${id}`).catch(() => undefined);
    }
  });

  test("curates a subset, routes calls, removes, and revokes", async ({}, testInfo) => {
    if (!api) return testInfo.skip();
    await maybeSpawn(BASIC_PORT, "basic");
    await maybeSpawn(SHARED_PORT, "shared");

    const basic = await createConnection(api, "vs-basic", BASIC_PORT);
    const shared = await createConnection(api, "vs-shared", SHARED_PORT);
    const server = await createServer(api, "vs-engineering");

    const unique = await addMapping(api, server.id, basic, "unique_tool");
    const sum = await addMapping(api, server.id, shared, "sum", "sum_shared");

    const activation = await api.post(
      `${API}/api/v1/virtual-servers/${server.id}/activate`,
    );
    expect(activation.status()).toBe(200);

    const credentialRes = await api.post(
      `${API}/api/v1/virtual-servers/${server.id}/credentials`,
      { data: { name: e2eName("vs-client") } },
    );
    const credential = await j<{
      id: string;
      token: string;
      setup: { mcp_url: string };
    }>(credentialRes, "scoped credential create");
    expect(credential.token.startsWith("go_")).toBeTruthy();
    expect(credential.setup.mcp_url).toContain(`/mcp/v/${server.endpoint}`);

    // Discovery at the dedicated endpoint shows only the two selections.
    const init = await mcp(
      credential.token,
      null,
      {
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: { protocolVersion: "2025-06-18" },
      },
      `/mcp/v/${server.endpoint}`,
    );
    expect(init.status).toBe(200);
    expect(init.sessionId).toBeTruthy();

    const list = await mcp(
      credential.token,
      init.sessionId,
      { jsonrpc: "2.0", id: 2, method: "tools/list" },
      `/mcp/v/${server.endpoint}`,
    );
    const names = (
      (list.payload.result as { tools?: Array<{ name: string }> } | undefined)
        ?.tools ?? []
    ).map((tool) => tool.name);
    expect(names.sort()).toEqual([sum.public_name, unique.public_name].sort());

    const call = await mcp(
      credential.token,
      init.sessionId,
      {
        jsonrpc: "2.0",
        id: 3,
        method: "tools/call",
        params: { name: "sum_shared", arguments: { a: 2, b: 5 } },
      },
      `/mcp/v/${server.endpoint}`,
    );
    expect(call.status).toBe(200);
    const text =
      (call.payload.result as { content?: Array<{ text?: string }> } | undefined)
        ?.content?.[0]?.text;
    expect(text).toBe("SHARED:7");

    // Removing a capability removes it from discovery and invocation.
    const removed = await api.delete(
      `${API}/api/v1/virtual-servers/${server.id}/mappings/${sum.id}`,
    );
    expect(removed.status()).toBe(204);
    const after = await mapList(api, server.id);
    expect(after.items.map((item) => item.public_name)).toEqual([
      unique.public_name,
    ]);

    // Revocation blocks the next request immediately.
    const revoked = await api.delete(
      `${API}/api/v1/virtual-servers/${server.id}/credentials/${credential.id}`,
    );
    expect(revoked.status()).toBe(204);
    const denied = await mcp(credential.token, null, {
      jsonrpc: "2.0",
      id: 4,
      method: "initialize",
    });
    expect(denied.status).toBe(401);
  });

  test("flags an upstream schema change and accepts it explicitly", async ({}, testInfo) => {
    if (!api) return testInfo.skip();
    await maybeSpawn(DRIFT_PORT, "drift");

    const drift = await createConnection(api, "vs-drift", DRIFT_PORT);
    const server = await createServer(api, "vs-drift-server");
    const mapping = await addMapping(api, server.id, drift, "report");
    expect((await api.post(`${API}/api/v1/virtual-servers/${server.id}/activate`)).status()).toBe(200);

    const credentialRes = await api.post(
      `${API}/api/v1/virtual-servers/${server.id}/credentials`,
      { data: { name: e2eName("vs-drift-client") } },
    );
    const credential = await j<{ token: string }>(credentialRes, "drift credential");

    const init = await mcp(credential.token, null, {
      jsonrpc: "2.0",
      id: 1,
      method: "initialize",
      params: { protocolVersion: "2025-06-18" },
    });
    const before = await mcp(credential.token, init.sessionId, {
      jsonrpc: "2.0",
      id: 2,
      method: "tools/list",
    });
    expect(
      ((before.payload.result as { tools?: unknown[] } | undefined)?.tools ?? [])
        .length,
    ).toBe(1);

    // The upstream changes its input schema.
    await fetch(`http://127.0.0.1:${DRIFT_PORT}/mutate`, { method: "POST" });

    // Staleness is detected on the next discovery pass (ADR-0007), which
    // hides the mapping until the change is reviewed and accepted.
    const after = await mcp(credential.token, init.sessionId, {
      jsonrpc: "2.0",
      id: 3,
      method: "tools/list",
    });
    expect(
      ((after.payload.result as { tools?: unknown[] } | undefined)?.tools ?? [])
        .length,
    ).toBe(0);

    const stale = await mapList(api, server.id);
    expect(stale.items[0].stale_reason).toBe("schema_changed");

    const accepted = await api.patch(
      `${API}/api/v1/virtual-servers/${server.id}/mappings/${mapping.id}`,
      { data: { accept_schema_change: true } },
    );
    expect(accepted.status()).toBe(200);
    const restored = await mapList(api, server.id);
    expect(restored.items[0].stale_reason).toBeNull();
  });

  test("foreign or guessed ids never resolve to a resource", async ({}, testInfo) => {
    if (!api) return testInfo.skip();
    const guessed = "00000000-0000-4000-8000-000000000001";
    for (const [method, url] of [
      ["GET", `${API}/api/v1/virtual-servers/${guessed}`],
      ["DELETE", `${API}/api/v1/virtual-servers/${guessed}`],
      ["GET", `${API}/api/v1/virtual-servers/${guessed}/mappings`],
      ["GET", `${API}/api/v1/virtual-servers/${guessed}/credentials`],
      ["POST", `${API}/api/v1/virtual-servers/${guessed}/activate`],
    ] as const) {
      const res = await api.fetch(url, { method });
      expect(res.status(), `${method} ${url}`).toBe(404);
    }
  });
});
