# GateOS

[![deploy](https://github.com/feryadialoi/gateos/actions/workflows/deploy.yml/badge.svg?branch=main)](https://github.com/feryadialoi/gateos/actions/workflows/deploy.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

Multi-user, secure MCP (Model Context Protocol) gateway and management platform.
Sign in with Google, register your own upstream MCP servers, and consume your
authorized tools through a single gateway endpoint from any MCP client, with
strict per-user isolation.

```text
Browser (Next.js) ── management API ──┐
                                       ├──> GateOS (Axum, Rust) ──> PostgreSQL
MCP client (Claude, Cursor, …) ── /mcp ┘            │
                                                    └──> Upstream MCP servers
```

## Layout

- `apps/server` — Rust backend (Axum, SQLx, PostgreSQL)
- `apps/web` — Next.js frontend
- `apps/cli`: `gateos` client with a terminal UI (ratatui) over the management API
- `docs/` — architecture, ADRs, OpenAPI contract, deployment and development guides
- `e2e/` — Playwright end-to-end suite

## Quick start

```bash
docker compose up -d postgres              # PostgreSQL on host port 15432
cp .env.example apps/server/.env           # set GATEOS_ENCRYPTION_KEY (openssl rand -base64 32)
make backend                               # http://127.0.0.1:8180, migrations run at boot
cd apps/web && npm install && npm run dev  # http://127.0.0.1:4300, proxies /api/v1 + /auth
```

Google SSO: set `GATEOS_GOOGLE_CLIENT_ID` / `GATEOS_GOOGLE_CLIENT_SECRET`
(redirect URI `http://127.0.0.1:4300/auth/google/callback`).

Production deployment: `docs/deployment.md`.

## Terminal UI

```bash
cd apps/cli && cargo install --path .     # installs the `gateos` binary
gateos login                               # browser sign-in, token kept in the OS keychain
gateos tui                                 # dashboard, connections, explorer, gateway, activity
```

`--server` / `GATEOS_URL` picks the web origin (default `http://127.0.0.1:4300`).
Login flow: ADR-0008.

## Using the gateway

Create a credential in the web UI (`/gateway`), then point your MCP client at it:

```json
{
  "mcpServers": {
    "gateos": {
      "url": "http://127.0.0.1:8180/mcp",
      "headers": { "Authorization": "Bearer go_xxx..." }
    }
  }
}
```

Tools are namespaced per connection (`{connection-slug}__{tool}`).

Large catalogs: set Tool exposure to **Tool search** on `/gateway` (or `m` in the
TUI Gateway tab). `tools/list` then returns only `gateos__search_tools` and
`gateos__call_tool` (ADR-0009).

## Quality gates

```bash
cd apps/server && cargo fmt --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test
cd apps/web && npm run typecheck && npm run lint && npm run build
cd apps/cli && cargo fmt --check && cargo clippy --all-targets -- -D warnings
cd e2e && npx playwright test
```

Integration tests need `GATEOS_TEST_DATABASE_URL`; see `docs/development.md`.

## Security

Upstream credentials are AES-256-GCM encrypted at rest; gateway tokens are
revocable and stored as hashes. Full model: `docs/architecture/security-model.md`
and `docs/architecture/threat-model.md`.
