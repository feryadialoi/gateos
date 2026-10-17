# Stein-Gate — Architecture Overview

## What Stein-Gate is

A multi-user, secure MCP gateway and management platform. Users sign in with Google SSO,
register their own upstream MCP servers (Notion, GitHub, custom), and consume their
authorized tools through a single gateway endpoint (`/mcp`) from any MCP client.

## Architectural style

Modular monolith (single Rust service) with pragmatic DDD module boundaries:

```text
apps/server/src/
├── bootstrap/        # config, pool, migrations, router assembly, graceful shutdown
├── platform/         # cross-cutting: crypto, db helpers, HTTP error model, telemetry, rate limits
└── modules/
    ├── identity/       # Google OIDC, users, browser sessions, OAuth flow state
    ├── connections/    # MCP connection domain, CRUD, testing, capability discovery
    ├── credentials/    # provider credential encryption (AES-256-GCM), gateway credentials
    ├── gateway/        # /mcp endpoint: JSON-RPC, sessions, namespacing, upstream routing
    ├── catalog/        # capability snapshots (tools/resources/prompts per connection)
    └── audit/          # audit event recording and querying
```

Each module follows `domain → application → infrastructure → interfaces` layering
(files per module: `domain.rs`, `application.rs`, `infrastructure.rs`, `interfaces.rs`).
The domain layer never depends on HTTP/DB transport types. Cross-module calls go through
application services, not handlers reach across into another module's repo.

## Runtime topology

```text
Browser (Next.js) ── management API /api/v1 ──┐
                                               ├──> Stein-Gate (Axum, Rust) ──> PostgreSQL
MCP client (Claude, Cursor) ── POST /mcp ─────┘            │
                                                           └──> Upstream MCP servers (rmcp client)
```

- **Downstream (MCP server role)**: hand-rolled JSON-RPC 2.0 over Streamable HTTP (ADR-0003/0005).
  Bearer gateway-credential auth. Per-user tool projection with `{slug}__{tool}` namespacing.
- **Upstream (MCP client role)**: rmcp 3.x streamable HTTP clients, cached per connection,
  auto lifecycle (2026-07-28 discover probe → legacy initialize fallback).
- **Management API**: OpenAPI contract at `docs/contracts/openapi.yaml`; browser auth via
  HttpOnly session cookie (ADR-0002).
- **Persistence**: PostgreSQL via SQLx with explicit embedded migrations (`sqlx::migrate!`).

## Request flows

### Connection test / discovery
`POST /api/v1/connections/{id}/test` → SSRF URL validation → upstream initialize (rmcp)
→ store capability snapshot (catalog) → update status/last_connected_at → audit event.

### Tool execution
`POST /mcp` (Bearer sg_…) → rate limit → Origin check → JSON-RPC parse →
if `initialize`: negotiate protocol version, issue Mcp-Session-Id, bind session→user →
else resolve session → `tools/list`: aggregate enabled connections' tools (snapshot cache) →
`tools/call`: parse namespace → resolve connection → ownership check → resolve upstream
credential (decrypt) → acquire upstream client (rmcp) → execute with timeout → translate
upstream result/error → audit `gateway.tool_executed` (name only, never arguments).

## Key invariants

1. Every tenant-owned table row carries `owner_user_id`; every repository method takes the owner as a parameter (ADR-0004).
2. Provider credentials are AES-256-GCM encrypted with an external key; never stored or logged in plaintext (ADR-0002, security-model).
3. Gateway tokens are stored only as SHA-256 verifiers; raw token shown exactly once.
4. Upstream MCP metadata and tool output are untrusted data — never executed as instructions, never echoed into logs with secrets.
5. The MCP protocol session (ephemeral, in-memory) is independent of browser sessions (persistent) and provider authorizations.

## Deployment & observability

- Docker Compose: PostgreSQL + server + web (Phase 8 adds production images).
- tracing with env-filtered structured logs; Prometheus metrics at `/metrics`
  (`stein_gate_http_requests_total`, `stein_gate_http_request_duration_seconds`,
  `stein_gate_mcp_tool_calls_total`, `stein_gate_mcp_tool_errors_total` — bounded cardinality labels only).
- Graceful shutdown on SIGTERM/SIGINT; readiness checks verify DB connectivity.

See also: domain-model.md, security-model.md, threat-model.md, docs/contracts/openapi.yaml.
