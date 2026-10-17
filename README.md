# Stein-Gate — README

Stein-Gate is a multi-user, secure MCP (Model Context Protocol) gateway and management platform.
Sign in with Google, register your own upstream MCP servers (Notion, GitHub, custom), and consume
your authorized tools through a single gateway endpoint from any MCP client — with strict per-user
isolation.

```text
Browser (Next.js) ── management API ──┐
                                       ├──> Stein-Gate (Axum, Rust) ──> PostgreSQL
MCP client (Claude, Cursor, …) ── /mcp ┘            │
                                                    └──> Upstream MCP servers (official rmcp SDK)
```

## Layout

- `apps/server` — Rust backend (Axum 0.8, SQLx, PostgreSQL, rmcp 3.x; modular monolith)
- `apps/web` — Next.js 16 + Tailwind v4 frontend (contract-typed API client)
- `docs/` — architecture (overview, domain model, security model, threat model), ADRs 0001–0005,
  OpenAPI contract (`docs/contracts/openapi.yaml`), research notes, planning trackers
- `scripts/dev-upstream-mcp.py` — controlled upstream MCP server for development and tests

## Quick start (local development)

Requirements: Docker, Rust 1.9x, Node 26, OpenSSL.

```bash
# 1) PostgreSQL (mapped to host port 15432 to avoid local collisions)
docker compose up -d postgres

# 2) Backend — copy .env.example to apps/server/.env and set STEIN_GATE_ENCRYPTION_KEY
openssl rand -base64 32   # -> STEIN_GATE_ENCRYPTION_KEY (apps/server/.env)
make backend              # serves http://127.0.0.1:8080 (migrations run at boot)

# 3) Frontend
cd apps/web && npm install && npm run dev  # http://localhost:3000 (proxies /api/v1 + /auth to :8080)
```

Google SSO: set `STEIN_GATE_GOOGLE_CLIENT_ID` / `STEIN_GATE_GOOGLE_CLIENT_SECRET` (authorized
redirect URI `http://localhost:3000/auth/google/callback`).

## Using the gateway with an MCP client

1. Create a gateway credential in the web UI (`/gateway`) — the token is shown exactly once.
2. Point your MCP client at the gateway:

```json
{
  "mcpServers": {
    "stein-gate": {
      "url": "http://localhost:8080/mcp",
      "headers": { "Authorization": "Bearer sg_xxx..." }
    }
  }
}
```

Tools are namespaced per connection: `{connection-slug}__{tool}` (rename-stable slugs).

## Quality gates

Backend: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`
(integration tests need `STEIN_GATE_TEST_DATABASE_URL`; see `docs/development.md`).
Frontend: `npm run typecheck && npm run lint && npm run build`.

## Security summary

- Provider credentials: AES-256-GCM envelope encryption, external master key, never stored in DB plaintext.
- Gateway tokens: 256-bit CSPRNG, stored as SHA-256 verifiers, revocable, shown once.
- SSRF: scheme/port policy + DNS-level filtering resolver on every upstream connection.
- MCP endpoint: per-token rate limit, 1 MiB body cap, Origin validation, session↔user binding.
- Full model: `docs/architecture/security-model.md` and `docs/architecture/threat-model.md`.
