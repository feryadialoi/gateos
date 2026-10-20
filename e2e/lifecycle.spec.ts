import {
  test,
  expect,
  makeAuthedContext,
  type APIRequestContext,
  createConnection,
  createCredential,
  deleteConnection,
  revokeCredential,
  mcpInitialize,
  mcpRpc,
  firstToolName,
  e2eName,
  cleanupLeftovers,
  type Connection,
} from "./helpers";

/**
 * Scenarios 2–9 (PLAN §18): connection lifecycle, gateway credential and
 * MCP client protocol, one resource per run, freshly named e2e-<ts>, with
 * cleanup. Serialized because they share one live resource chain.
 */
test.describe.serial("scenarios 2-9: connection → credential → MCP client → revoke", () => {
  let api: APIRequestContext;
  let conn: Connection;
  let credentialId: string;
  let rawToken: string;
  const stamp = e2eName("lifecycle");

  test.beforeAll(async ({ playwright }, testInfo) => {
    api = (await makeAuthedContext(playwright, (reason) =>
      testInfo.skip(true, reason),
    )) as APIRequestContext;
    if (api) await cleanupLeftovers(api);
  });

  test.afterAll(async () => {
    if (!api) return;
    if (conn?.id) await deleteConnection(api, conn.id).catch(() => undefined);
    if (credentialId) await revokeCredential(api, credentialId).catch(() => undefined);
    await cleanupLeftovers(api).catch(() => undefined);
    await api.dispose();
  });

  // Scenario 2: user adds MCP connection
  test("adds an MCP connection", async () => {
    conn = await createConnection(api, stamp, "https://e2e-invalid.invalid/mcp");
    expect(conn.id).toBeTruthy();
  });

  // Scenario 3: user validates connection (wizard validation for a bogus URL must fail)
  test("validates the connection and reports failure", async () => {
    const res = await api.post("/api/v1/connections/validate", {
      data: {
        display_name: stamp,
        description: "created by e2e suite — safe to delete",
        auth_type: "none",
        server_url: "https://e2e-invalid.invalid/mcp",
      },
    });
    expect(res.status()).toBe(200);
    const result = await res.json();
    expect(result.ok).toBe(false);
    expect(result.error).toBeTruthy();
  });

  // Scenario 4: user views discovered tools
  test("views discovered tools", async () => {
    const res = await api.get("/api/v1/tools");
    expect(res.status()).toBe(200);
    const body = await res.json();
    expect(Array.isArray(body.items)).toBe(true);
    const tools = body.items as Array<Record<string, unknown>>;
    expect(tools.length).toBeGreaterThan(0);
    for (const tool of tools) {
      // Aggregated tools: gateway namespaced tool + originating connection.
      expect(String(tool.gateway_tool_name)).toBeTruthy();
      expect(String(tool.tool_name)).toBeTruthy();
      expect(tool.connection_name).toBeTruthy();
    }
  });

  // Scenario 5: user creates gateway credential (raw token captured once here)
  test("creates a gateway credential", async () => {
    const { credential, rawToken: token } = await createCredential(api, stamp);
    credentialId = credential.id;
    rawToken = token;
    expect(credentialId).toBeTruthy();
    expect(token).toMatch(/^go_/);
  });

  // Scenario 6: MCP client connects (initialize handshake)
  test("MCP client connects via initialize handshake", async () => {
    const { status, sessionId, body } = await mcpInitialize(api, rawToken);
    expect(status).toBe(200);
    expect(sessionId).toBeTruthy();
    expect(body.jsonrpc).toBe("2.0");
    expect(body.error).toBeUndefined();
    expect(body.result?.protocolVersion).toBeTruthy();
  });

  // Scenario 7: MCP client executes an authorized tool
  test("MCP client lists and executes an authorized tool", async () => {
    const init = await mcpInitialize(api, rawToken);
    const sessionId = init.sessionId;
    expect(sessionId).toBeTruthy();

    const listed = await firstToolName(api, rawToken, sessionId);
    expect(listed.status).toBe(200);
    expect(listed.name).toBeTruthy();

    const res = await mcpRpc(api, rawToken, sessionId, 3, "tools/call", {
      name: listed.name,
      arguments: {},
    });
    expect(res.status()).toBe(200);
    const body = await res.parsed();
    expect(body.error).toBeUndefined();
    expect(body.result).toBeTruthy();
  });

  // Scenario 8: user revokes the credential
  test("user revokes the gateway credential", async () => {
    const res = await api.delete(`/api/v1/gateway/credentials/${credentialId}`);
    expect(res.status()).toBe(204);
  });

  // Scenario 9: revoked credential is rejected by the gateway
  test("gateway rejects the revoked credential", async () => {
    const { status } = await mcpInitialize(api, rawToken);
    expect(status).toBe(401);
  });
});
