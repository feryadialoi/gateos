# GateOS — Architecture Overview

## What GateOS is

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
    ├── gateway/        # /mcp endpoint: JSON-RPC, sessions, namespacing, upstream routing,
    │                   #   OAuth 2.1 authorization server for MCP clients (SSO grants)
    ├── servers/        # virtual MCP servers: curated capability projections + scoped credentials (ADR-0007)
    ├── catalog/        # capability snapshots (tools/resources/prompts per connection)
    └── audit/          # audit event recording and querying
```

Each module follows `domain → application → infrastructure → interfaces` layering
(files per module: `domain.rs`, `application.rs`, `infrastructure.rs`, `interfaces.rs`).
The domain layer never depends on HTTP/DB transport types.

## Runtime topology

```text
Browser (Next.js) ── management API /api/v1 ──┐
                                               ├──> GateOS (Axum, Rust) ──> PostgreSQL
MCP client (Claude, Cursor) ── POST /mcp ─────┘            │
    (OAuth SSO grant or static token)                      └──> Upstream MCP servers (rmcp client)
                     ▲                                                  │
                     └── OAuth 2.1 AS: /oauth/*, /.well-known/* ◄──────┘✗ (provider OAuth is outbound)
```

- **Downstream (MCP server role)**: hand-rolled JSON-RPC 2.0 over Streamable HTTP (ADR-0003/0005).
  Two credential paths: static `go_` gateway tokens and OAuth 2.1 client-app grants (`gom_`)
  issued by the built-in authorization server after browser consent tied to the user's Google
  SSO session (migration 0003; `gateway/clientauth.rs` + `gateway/oauth_server.rs`).
  Both credentials may optionally be scoped to one virtual server (`virtual_server_id`,
  migration 0005 / ADR-0007).
- **Upstream (MCP client role)**: rmcp 3.x streamable HTTP clients, cached per connection,
  auto lifecycle (2026-07-28 discover probe → legacy initialize fallback). Provider OAuth
  connections (Notion) store tokens in the encrypted vault and refresh transparently.
- **Management API**: OpenAPI contract at `docs/contracts/openapi.yaml`; browser auth via
  HttpOnly session cookie (ADR-0002).
- **Persistence**: PostgreSQL via SQLx with explicit embedded migrations (`sqlx::migrate!`).

## Request flows

### Connection test / discovery
`POST /api/v1/connections/{id}/test` → SSRF URL validation → upstream initialize (rmcp)
→ store capability snapshot (catalog) → update status/last_connected_at → audit event.

### Tool execution
`POST /mcp` (Bearer gom_/go_) → rate limit → Origin check → JSON-RPC parse →
if `initialize`: negotiate protocol version, issue Mcp-Session-Id, bind session→user →
else resolve session → `tools/list`: live-first aggregation (upstream reachable) with
per-connection snapshot fallback → `tools/call`: parse namespace → resolve connection →
ownership check → resolve credential (static bearer / OAuth refresh) → acquire upstream
client (rmcp) → execute with timeout → translate result/error → audit `gateway.tool_executed{tool, via}`.

### MCP client OAuth SSO (downstream)
`POST /oauth/register` (agent) → consent page (`/consent`) tied to the signed-in user →
`POST /oauth/token` with PKCE → `gom_` grant (30-day access, rotating refresh) → revocable
via `/gateway` → Connected apps. Consent may limit the grant to one active virtual server;
the scope is copied across refresh rotations and can never be widened.

### Virtual server routing (downstream)
`POST /mcp` or `POST /mcp/v/{endpoint_identifier}` (Bearer `go_`/`gom_`) → credential scope
(`virtual_server_id`) → active server → stored mapping by public name → owned, enabled upstream
connection → the same upstream credential/SSRF/timeout/audit path as the global endpoint.
Discovery (`tools/list`) returns only enabled, non-stale mappings of that server; schema
fingerprint mismatches mark a mapping stale and remove it from discovery until the owner
accepts the new schema. Endpoint ids are lookup keys, never authorization.

### Provider OAuth (upstream)
`POST /api/v1/connections/{id}/authorize` → RFC 9728/8414 discovery + RFC 7591 dynamic
registration → Notion/other consent screen → `/auth/provider/callback` → code+PKCE
exchange → token document encrypted into `connection_credentials` → transparent refresh
rotation on use (audited `connection.oauth_refreshed`).

## Key invariants

1. Every tenant-owned table row carries `owner_user_id`; every repository method takes the owner as a parameter (ADR-0004).
2. Provider credentials and client-app tokens are hashed-or-AES-256-GCM-encrypted with an external key; never stored or logged in plaintext.
3. Gateway tokens and OAuth grants are verifiable only via hash lookups; grants rotate on refresh; revocation is instant.
4. Upstream MCP metadata and tool output are untrusted data — never executed as instructions, never echoed into logs with secrets.
5. The MCP protocol session (ephemeral, in-memory) is independent of browser sessions (persistent) and provider authorizations.
6. OAuth metadata endpoints (issuer) must match the configured public URLs (deployment doc §1) — agents trust the challenge chain.
7. Virtual-server authorization is derived only from the credential's stored scope; paths, bodies, and ids can narrow but never widen it. Mapping routes are stored `(connection_id, upstream_name)` pairs, not parsed public names (ADR-0007).

## Deployment & observability

- Docker Compose with `deploy` profile: postgres + server + web (Dockerfiles in Phase 8).
- tracing with env-filtered structured logs; `GATEOS_LOG_FORMAT=json` for machine parsing.
- Prometheus metrics at `/metrics` (`gateos_http_requests_total`,
  `gateos_http_request_duration_seconds`, `gateos_mcp_tool_calls_total` —
  bounded cardinality labels only).
- Graceful shutdown on SIGTERM/SIGINT; readiness checks verify DB connectivity.
- OpenTelemetry span export is the remaining Phase 7 item (documented, not yet wired).

See also: domain-model.md, security-model.md, threat-model.md, docs/contracts/openapi.yaml, docs/deployment.md.
