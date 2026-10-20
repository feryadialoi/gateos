# GateOS — README

GateOS is a multi-user, secure MCP (Model Context Protocol) gateway and management platform.
Sign in with Google, register your own upstream MCP servers (Notion, GitHub, custom), and consume
your authorized tools through a single gateway endpoint from any MCP client — with strict per-user
isolation. Virtual MCP servers let you expose curated subsets of those connections to specific
clients, each with its own endpoint, capability set, and scoped credential.

```text
Browser (Next.js) ── management API ──┐
                                       ├──> GateOS (Axum, Rust) ──> PostgreSQL
MCP client (Claude, Cursor, …) ── /mcp ┘            │
                                                    └──> Upstream MCP servers (official rmcp SDK)
```

## Layout

- `apps/server` — Rust backend (Axum 0.8, SQLx, PostgreSQL, rmcp 3.x; modular monolith)
- `apps/web` — Next.js 16 + Tailwind v4 frontend (contract-typed API client)
- `docs/` — architecture (overview, domain model, security model, threat model), ADRs 0001–0007,
  OpenAPI contract (`docs/contracts/openapi.yaml`), deployment guide (`docs/deployment.md`),
  development guide (`docs/development.md`), progress/handoff docs (`docs/progress/`),
  research notes, planning trackers
- `scripts/dev-upstream-mcp.py` — controlled upstream MCP server for development and tests
- `scripts/test-virtual-upstream.py` — scenario upstream (duplicate names, schema drift, hostile
  metadata, slow calls) for virtual-server tests
- `e2e/` — Playwright end-to-end suite (gateway lifecycle + virtual servers)

## Quick start (local development)

Requirements: Docker, Rust 1.9x, Node 26, OpenSSL.

```bash
# 1) PostgreSQL (mapped to host port 15432 to avoid local collisions)
docker compose up -d postgres

# 2) Backend — copy .env.example to apps/server/.env and set GATEOS_ENCRYPTION_KEY
openssl rand -base64 32   # -> GATEOS_ENCRYPTION_KEY (apps/server/.env)
make backend              # serves http://127.0.0.1:8180 (migrations run at boot)

# 3) Frontend
cd apps/web && npm install && npm run dev  # http://localhost:4300 (proxies /api/v1 + /auth to :8180)

# Optional: full stack via Docker (server + web + postgres)
docker compose --profile deploy up -d --build
```

Google SSO: set `GATEOS_GOOGLE_CLIENT_ID` / `GATEOS_GOOGLE_CLIENT_SECRET` (authorized
redirect URI `http://localhost:4300/auth/google/callback`).

## Using the gateway with an MCP client

1. Create a gateway credential in the web UI (`/gateway`) — the token is shown exactly once.
2. Point your MCP client at the gateway:

```json
{
  "mcpServers": {
    "gateos": {
      "url": "http://localhost:8180/mcp",
      "headers": { "Authorization": "Bearer go_xxx..." }
    }
  }
}
```

Tools are namespaced per connection: `{connection-slug}__{tool}` (rename-stable slugs).

### Virtual MCP servers

Create a virtual server (`/virtual-servers`) to expose only selected capabilities from one or
more connections. Each server gets an opaque endpoint id and its own scoped credential:

```json
{
  "mcpServers": {
    "engineering": {
      "url": "http://localhost:8180/mcp/v/vs_xxxxxxxxxxxx",
      "headers": { "Authorization": "Bearer go_xxx..." }
    }
  }
}
```

- Plain `/mcp` with an unscoped `go_`/`gom_` credential keeps the legacy all-connections view.
- A scoped credential works at `/mcp` and at `/mcp/v/{endpoint_id}`, but only for that server.
- Public capability names are stable aliases; removing one, disabling a mapping, disabling the
  server or an upstream connection, or revoking the credential blocks use on the next request.
- Upstream schema changes mark mappings stale; they leave discovery until you accept the new
  schema (or remove them). See ADR-0007.

## Quality gates

Backend: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`
(integration tests need `GATEOS_TEST_DATABASE_URL`; see `docs/development.md`).
Frontend: `npm run typecheck && npm run lint && npm run build`.
E2E: `cd e2e && npm install && npx playwright install chromium && npx playwright test`
(needs the stack running; see `e2e/README.md`).

## Security summary

- Provider credentials: AES-256-GCM envelope encryption, external master key, never stored in DB plaintext.
- Gateway tokens: 256-bit CSPRNG, stored as SHA-256 verifiers, revocable, shown once.
- SSRF: scheme/port policy + DNS-level filtering resolver on every upstream connection.
- MCP endpoint: per-token rate limit, 1 MiB body cap, Origin validation, session↔user binding.
- Full model: `docs/architecture/security-model.md` and `docs/architecture/threat-model.md`.
