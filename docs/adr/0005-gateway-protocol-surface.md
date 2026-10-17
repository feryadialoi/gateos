# ADR-0005: Gateway Protocol Surface — Hand-Rolled JSON-RPC Server + rmcp Upstream Clients

## Status
Accepted

## Context
The gateway acts as an MCP server toward AI clients and as an MCP client toward upstream providers. rmcp is Tier 1 and supports both roles. The gateway is not a general-purpose MCP server: it exposes a security-filtered, namespaced projection of each user's authorized upstream tools.

## Requirements
- Per-request authentication and user resolution on the downstream endpoint (bearer gateway credential).
- Strict control over tool naming, filtering, error translation, timeouts, and telemetry.
- Broad compatibility toward heterogeneous upstream providers (modern + legacy eras).

## Alternatives
1. **rmcp for both roles** — server-side handler integration must bridge per-request HTTP auth context into the MCP session lifecycle; the gateway's exposing surface is narrow (initialize, tools/list, tools/call, ping) and audit/security requirements demand precise control of every dispatch path.
2. **Hand-rolled for both roles** — reimplements transport/version-negotiation complexity upstream where rmcp already solves it.
3. **Hand-rolled downstream + rmcp upstream (chosen).**

## Evidence
- rmcp client lifecycle modes directly cover the upstream need (`ClientLifecycleMode::Auto` probes `server/discover` and falls back to legacy `initialize`).
- The downstream exposing surface is small and stable (ADR-0003): initialize, `notifications/initialized`, ping, tools/list, tools/call (+ DELETE/GET transport mechanics ~100 lines). JSON-RPC 2.0 types map 1:1 onto serde models — a few hundred lines, fully testable.
- Security posture (PLAN §5.4, §7): every downstream message passes through authn → user resolution → ownership check → namespaced tool resolution. A hand-rolled dispatcher keeps this chain in one auditable place.

## Trade-offs
- We own the downstream JSON-RPC and Streamable HTTP mechanics (mitigated by conformance-style contract tests with a real MCP client implementation in the test suite).
- Upstream protocol breadth (batching quirks, SSE responses, 2026-07-28 lifecycle) is delegated to rmcp.

## Decision
- Downstream `/mcp` is implemented by hand in Axum: JSON-RPC 2.0 serde models, Streamable HTTP mechanics per ADR-0003, bearer gateway credential auth, in-memory MCP session registry (session id → user binding, TTL 24h, capped at 1024 sessions).
- Upstream connections use rmcp's streamable HTTP client transport, cached per connection id, created on demand, invalidated on connection refresh/update, destroyed after idle TTL.
- Tool namespacing (see domain-model): `{connection_slug}__{sanitized_tool_name}`; aggregation dedupes deterministically.

## Consequences
- One fewer integration point for per-request auth into an MCP SDK server framework.
- The JSON-RPC layer is covered by unit + protocol tests; any future 2026-07-28 native implementation (server/discover) extends the same dispatcher.

## Validation
- `cargo test`: JSON-RPC parsing table tests; gateway integration test runs a full initialize → tools/list → tools/call flow against a stub upstream with two simulated users; unknown protocol version returns 400; missing/invalid session on non-initialize POST returns 400; DELETE ends the session.
