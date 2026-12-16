# ADR-0011: Local Connector: stdio MCP Servers Run on the User's Machine

## Status
Proposed

## Context
Many MCP servers ship only a stdio transport: the client starts a process
(`npx -y @modelcontextprotocol/server-filesystem ~/notes`, `uvx mcp-server-git`)
and speaks JSON-RPC over its stdin and stdout. GateOS connects to upstreams
only through Streamable HTTP (ADR-0003); `mcp_connections.transport_type`
allows `streamable_http` and `builtin` (migration 0005) and
`UpstreamManager` builds only a `StreamableHttpClientTransport`.

The gateway runs on a VPS (`gateos.feryadi.dev`), one server process behind
nginx. It cannot start a process on the user's machine, and most stdio
servers are useful precisely because they reach that machine: its files, its
git repositories, its local databases, its signed-in CLIs.

The client side needs nothing: Claude Code, Codex and the other clients
already reach `/mcp` over HTTP. The gap is upstream only.

## Requirements
- A user can expose a stdio MCP server through the gateway, and every client
  of that user sees its tools like any other connection.
- No user-supplied command ever runs on the VPS.
- No inbound port, port forwarding or public URL on the user's machine.
- Secrets the stdio server needs (environment, files) stay on the user's
  machine and never pass through the gateway.
- A tool call to a local connection goes through the same ownership check,
  audit, metrics and span as any other call (`execute_tool`).

## Alternatives
1. **Local connector in the `gateos` CLI (chosen).** The CLI starts the stdio
   server on the user's machine and holds one outbound WebSocket to the
   gateway. The gateway is the MCP client; the CLI only moves bytes between
   the socket and the process.
2. **The gateway starts the process in a container on the VPS.** Runs code
   chosen by any tenant on a shared server, needs a sandbox service to
   operate, and the process still cannot reach the user's files. Rejected for
   user-supplied commands. A curated list of approved servers could reuse
   this later; it is out of scope here.
3. **User runs a stdio to HTTP bridge (`supergateway`, `mcp-proxy`) and a
   tunnel (`cloudflared`, `ngrok`), then adds the public URL as a normal
   connection.** Works today with no GateOS change, but exposes an
   unauthenticated MCP server on the public internet, and the user operates
   two extra tools. Documented as a workaround, not the supported path.
4. **The CLI speaks MCP itself and relays parsed requests.** The CLI would
   need its own MCP client and would track protocol changes. A byte relay is
   smaller and leaves one MCP client in the system: the gateway's rmcp client.

## Decision

### Shape for the user
```
gateos connect notes -- npx -y @modelcontextprotocol/server-filesystem ~/notes
```
- `notes` is the connection slug. If the user has no connection with that
  slug, the CLI creates one through the management API; if it exists and is
  `local`, the CLI attaches to it; any other transport is refused.
- Everything after `--` is the command. It is kept only in the CLI process.
  The gateway never stores or receives it, so the gateway cannot make the
  CLI run anything else.
- The command runs in the CLI's working directory and environment. The
  child's stderr is printed to the terminal, prefixed with the slug.
- The command runs in the foreground until Ctrl-C. Running it as a service
  (launchd, systemd) is left to the user for now.

### Data model
- `transport_type` gains `local`. A local connection has
  `server_url = local://<slug>`, `auth_type = none` and no stored credential.
  The URL is never dialed, as with `builtin://`.
- No new table. Which connections are live is in-memory state in the server
  process (see Consequences on scaling).

### Tunnel
- Endpoint: `GET /connector/tunnel?connection_id=<uuid>`, upgraded to a
  WebSocket. Authenticated with the CLI session token
  (`Authorization: Bearer`, ADR-0008). The connection must be owned by that
  user and be `local`; otherwise 403 before the upgrade.
- Each text frame is one JSON-RPC message, exactly one line of the child's
  stdout or one line written to its stdin (MCP stdio framing: newline
  delimited, no embedded newlines). The CLI does not parse them.
- Limits: 4 MiB per frame; a larger frame closes the tunnel with close code
  1009 and the CLI reports it.
- Keepalive: the server sends a WebSocket ping every 30 s; no pong within
  90 s closes the tunnel. This also keeps nginx's `proxy_read_timeout` from
  closing an idle tunnel.
- One live tunnel per connection. A new tunnel for the same connection
  replaces the old one, which is closed with code 4000 and a reason; this
  covers a laptop that woke up and reconnected before the old socket timed
  out.

### Gateway side
- On tunnel open the gateway builds an rmcp client over the socket (rmcp
  accepts a `Sink + Stream` transport), runs the normal lifecycle
  (`ClientLifecycleMode::Auto`, same as ADR-0003), lists tools and stores a
  catalog snapshot, exactly as `refresh` does for HTTP upstreams. So
  discovery happens on every connect with no user action.
- A `notifications/tools/list_changed` from the child triggers the same
  discovery again.
- `tools/call` for a local connection goes through `execute_tool` and the
  existing `CALL_TIMEOUT` (30 s), routed to the live rmcp client instead of
  `UpstreamManager`.
- Requests the child sends to the client (sampling, elicitation, roots) get
  the rmcp client's default answer, the same as HTTP upstreams today.

### When the connector is offline
- `tools/list`, search mode and code mode omit the tools of a local
  connection with no live tunnel, so agents are not offered tools that
  cannot run.
- A `tools/call` that arrives anyway (a client with a stale list) returns an
  in-band `isError` result: `local connector "notes" is offline; run gateos
  connect notes on the machine that hosts it`.
- The web UI and TUI show the connection as `online` or `offline`, with the
  time it was last seen.

### CLI side
- If the WebSocket drops, the CLI stops the child and reconnects with
  backoff from 1 s doubling to 30 s, then starts the child again. A
  reconnect begins a fresh MCP lifecycle on the gateway side, and an MCP
  server cannot be initialized twice on one stdin.
- If the child exits, the CLI closes the tunnel, prints the exit status and
  the last stderr lines, and exits non-zero. It does not restart a crashing
  command in a loop.
- If the session token expires (`GATEOS_SESSION_TTL_SECS`), the tunnel is
  closed with code 4001 and the CLI tells the user to run `gateos login`.

## Security notes
- The gateway can send the child only MCP messages, and only to the command
  the user typed. The worst a compromised gateway can do is call the tools
  that server already offers, which is the same trust the user gives any MCP
  client they connect it to.
- Another user cannot reach the tunnel: ownership is checked before the
  upgrade, and `resolve_gateway_tool` already scopes tool names to the
  caller's own connections.
- A gateway credential (`go_...`) does not open a tunnel; only a CLI session
  token does, keeping management and gateway access separate (ADR-0002).
- Revoking the session (logout, "sign out everywhere") closes its tunnels.
- Tool arguments and results pass through the gateway, as they do for HTTP
  upstreams. Audit records the call, not its payload (PLAN §15).

## Consequences
- stdio servers work through GateOS for every client of the user, with no
  port opened on their machine.
- Tools of a local connection exist only while the CLI runs. A user who
  wants them all day runs `gateos connect` as a service.
- Tunnel state lives in one server process. Production runs one instance
  today; a second instance would need tunnel routing (sticky by connection
  or a shared broker). This matches the in-memory MCP session limitation
  already recorded in ADR-0003.
- nginx gains a `location /connector/` block with the same upgrade headers
  as `/mcp` (`docs/vps-deployment.md`).
- The server gains axum's `ws` feature; the CLI gains a WebSocket client
  (`tokio-tungstenite` with rustls).

## Validation
- Server tests (`tests/local_connector.rs`) with a test WebSocket client
  playing the CLI and a stub stdio server behind it:
  - tunnel open runs discovery and the tools appear in `tools/list`;
  - `tools/call` round trip, with one audit event;
  - tunnel closed: tools leave `tools/list`, a call returns the offline
    `isError`;
  - another user's session token, a gateway credential, or a non-local
    connection is refused with 403 before the upgrade;
  - a second tunnel replaces the first (close code 4000);
  - an oversized frame closes the tunnel with 1009;
  - `list_changed` from the child refreshes the snapshot.
- CLI test: `gateos connect` against a local server with a real stdio server
  (`npx -y @modelcontextprotocol/server-everything`), one tool called from
  Claude Code through `/mcp`, then Ctrl-C and the tools go offline.
