# ADR-0003: MCP Transport — Streamable HTTP Only

## Status
Accepted

## Context
The gateway must serve external MCP clients (downstream) and connect to upstream MCP providers. MCP has had three HTTP transport eras: HTTP+SSE (2024-11-05, deprecated), session-based Streamable HTTP (2025-03-26 → 2025-11-25), and the stateless core of 2026-07-28.

## Requirements
- Serve the deployed client ecosystem (Claude, Cursor, custom agents) reliably.
- No deprecated transport behavior unless explicitly required.
- Secure defaults: Origin validation, protocol version handling, session semantics.

## Alternatives
1. **HTTP+SSE (2024-11-05)** — deprecated since 2025-03-26; excluded.
2. **Session-based Streamable HTTP (2025-03-26/2025-06-18/2025-11-25)** — what the deployed ecosystem speaks.
3. **2026-07-28 native (server/discover, stateless)** — newest, but the lifecycle and client ecosystem are still consolidating; SDK support for the native discover lifecycle is newer.

## Evidence
- modelcontextprotocol.io specification tree (2025-03-26, 2025-06-18, 2025-11-25, 2026-07-28, draft): Streamable HTTP replaced HTTP+SSE; 2025-11-25 hardens Origin validation (403); 2026-07-28 removes GET streams and protocol-level sessions; servers that do not implement a requested version MUST return 400 `UnsupportedProtocolVersionError` listing supported versions, after which modern clients retry with an advertised version or fall back to legacy `initialize`.
- rmcp 3.5.1 implements 2026-07-28 with compat for 2025-11-25 and earlier.

## Trade-offs
- Not natively implementing the 2026-07-28 `server/discover` lifecycle means newest-era clients must negotiate down (spec-supported path) until MVP+1.
- Session-based semantics require per-session state in the gateway (in-memory, TTL-bound); horizontal scaling needs a shared session store later (documented in roadmap).

## Decision
- Downstream (gateway as MCP server): initialize-based Streamable HTTP. Supported protocol versions: `2025-03-26`, `2025-06-18`, `2025-11-25`. Echo the requested version when supported; otherwise respond `400 UnsupportedProtocolVersionError` with the supported list (2026-07-28-era clients then negotiate down per spec). Missing `MCP-Protocol-Version` header treated as `2025-03-26` per spec.
- `GET /mcp` → `405` (we offer no standalone SSE stream; we send no server-initiated messages).
- `DELETE /mcp` → terminates the MCP session.
- Upstream (gateway as MCP client): rmcp client with `ClientLifecycleMode::Auto` (probe `server/discover`, fall back to legacy initialize) so both modern and legacy providers work.

## Consequences
- No HTTP+SSE endpoints are hosted.
- Origin header validation is mandatory (403 on mismatch); allowed origins configurable.
- `Mcp-Session-Id` is issued at initialize, stored in-memory with TTL; the binding session→user is also kept in-memory (connections/auth are persisted in PostgreSQL; only the ephemeral protocol session is not).

## Validation
- Contract tests with a controlled MCP test server downstream client and upstream stub covering: initialize + version negotiation, tools/list, tools/call, notification → 202, unknown version → 400, DELETE → session terminated.
