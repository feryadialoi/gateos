# Research Notes — MCP Specification and SDK Maturity

Date: 2026-10-17
Sources consulted: modelcontextprotocol.io (specification tree), GitHub `modelcontextprotocol/rust-sdk` releases, crates.io `rmcp`, MCP project SDK tier listing (PR #3287), MCP blog (2026-07-28 release post).

## Specification timeline

| Revision | Status | Notes |
|---|---|---|
| 2024-11-05 | Deprecated | Original HTTP+SSE transport. New implementations SHOULD NOT adopt it. |
| 2025-03-26 | Superseded | Introduced Streamable HTTP (replaces HTTP+SSE), JSON-RPC batching, OAuth 2.1 authorization framework, tool annotations. |
| 2025-06-18 | Stable (widely deployed) | Adds `MCP-Protocol-Version` header on subsequent HTTP requests; missing header defaults to `2025-03-26`. |
| 2025-11-25 | Stable (previous release) | Session-based Streamable HTTP as commonly deployed; 403 Forbidden for invalid `Origin`; SSE polling clarifications (SEP-1699). |
| 2026-07-28 | Current stable | Stateless core: no GET stream endpoint, no protocol-level sessions, header-carrying self-contained requests; `server/discover` lifecycle; `subscriptions/listen`; MRTR (SEP-2322); standard HTTP routing headers (SEP-2243). |

## Streamable HTTP mechanics (2025-03-26 → 2025-11-25 era)

- Single MCP endpoint (e.g. `POST /mcp`). Every JSON-RPC message is a new HTTP POST.
- Client MUST send `Accept: application/json, text/event-stream`.
- Body: single JSON-RPC request/notification/response (batching allowed in 2025-03-26).
- Notifications accepted → `202 Accepted` with no body.
- Requests answered with `Content-Type: application/json` or `text/event-stream` (both must be supported by clients).
- Server MAY assign `Mcp-Session-Id` in the initialize response; clients MUST echo it on subsequent requests. Servers requiring it MUST answer requests without it with 400.
- `HTTP DELETE` to the endpoint terminates the session.
- `GET /mcp` may open a standalone SSE stream; a server MAY answer `405 Method Not Allowed` instead.
- `MCP-Protocol-Version` header SHOULD be sent on subsequent requests; if absent, servers assume `2025-03-26`.
- Invalid `Origin` header → `403 Forbidden` (hardened in 2025-11-25).
- Unsupported/invalid protocol version header → `400 Bad Request`.

## 2026-07-28 differences

- Stateless core; no `Mcp-Session-Id`, no GET stream, no `Last-Event-ID` resumption.
- `server/discover` lifecycle replaces `initialize` for new clients; legacy fallback documented.
- Every POST MUST include `MCP-Protocol-Version`; mismatch with `_meta["io.modelcontextprotocol/protocolVersion"]` → 400 `HeaderMismatch`.
- Servers not implementing a requested version MUST return 400 `UnsupportedProtocolVersionError` listing supported versions; modern clients retry with an advertised version or fall back to the legacy `initialize` handshake.
- Long-lived notifications via `subscriptions/listen` instead of GET streams.

## Rust SDK (rmcp) maturity — verified against official sources

Jev was asked whether the official Rust SDK was mature enough (answer: 0.33 — skeptical).
This was **verified against official sources and overturned**:

- `modelcontextprotocol/rust-sdk` promoted **Tier 2 → Tier 1** on 2026-08-21 (PR #3287) with evidence: server conformance **67/67**, client conformance **50/50**, stable `rmcp 3.0.1`, same-day spec tracking, published VERSIONING/DEPENDENCY_POLICY/ROADMAP.
- Current release `rmcp 3.5.1` (2026-10-05); v3.x line tracks the `2026-07-28` spec while remaining compatible with `2025-11-25` and earlier.
- 36.9M total downloads, 2,241 dependents on crates.io; 4,014 GitHub stars.
- Client lifecycle support includes `ClientLifecycleMode::Auto` (probe `server/discover`, fall back to legacy `initialize`) — exactly what a gateway connecting to heterogeneous upstream providers needs.

Conclusion: no material blocker for Rust. See ADR-0001.

## Remote MCP provider endpoints (initial presets)

- Notion (official remote MCP): `https://mcp.notion.com/mcp` (OAuth to Notion; out of MVP scope — bearer/API-key connections only for MVP).
- GitHub (official remote MCP): `https://api.githubcopilot.com/mcp/` (PAT bearer).
- Presets are UX sugar only; the connection wizard accepts any URL. Endpoint reachability is validated by the connection test flow, not hardcoded assumptions.

## Decisions recorded

- ADR-0001: Rust + Axum + rmcp + SQLx + PostgreSQL.
- ADR-0003: Streamable HTTP only; initialize-based protocol surface for downstream clients (2025-03-26/2025-06-18/2025-11-25), 2026-07-28 native lifecycle out of MVP scope with spec-compliant `UnsupportedProtocolVersionError` response.
- ADR-0005: hand-rolled JSON-RPC gateway endpoint (narrow surface, full auth control) + rmcp client for upstream connectivity.
