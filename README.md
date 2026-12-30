<div align="center">

# 🛡️ GateOS

**One secure MCP gateway for every user: bring your own MCP servers, use their tools from any MCP client.**

[![deploy](https://github.com/feryadialoi/gateos/actions/workflows/deploy.yml/badge.svg?branch=main)](https://github.com/feryadialoi/gateos/actions/workflows/deploy.yml)
![Rust 2024](https://img.shields.io/badge/rust-2024-b7410e?logo=rust)
![Next.js 16](https://img.shields.io/badge/Next.js-16-black?logo=nextdotjs)
![PostgreSQL](https://img.shields.io/badge/PostgreSQL-336791?logo=postgresql&logoColor=white)
![MCP gateway](https://img.shields.io/badge/MCP-gateway-8a63d2)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[Why GateOS](#-why-gateos) · [How it fits](#-how-it-fits) · [Quick start](#-quick-start) · [Using the gateway](#-using-the-gateway) · [Terminal UI](#-terminal-ui) · [Security](#-security)

</div>

## ✨ Why GateOS

Sign in with Google, register your own upstream MCP servers, and consume your authorized
tools through a single gateway endpoint from any MCP client, with strict per-user isolation.

| Capability | What you get |
|---|---|
| 🔐 **Google sign-in** | Full OIDC validation with state and PKCE, HttpOnly server-side sessions you can revoke (ADR-0002) |
| 🔌 **Bring your own servers** | Register any Streamable HTTP MCP server, test it, and see its tools, resources and prompts; provider OAuth (Notion) refreshes on its own |
| 🚪 **One endpoint** | Every authorized tool behind `/mcp`, namespaced per connection as `{connection-slug}__{tool}` |
| 🔎 **Tool search mode** | Large catalogs collapse to `gateos__search_tools` and `gateos__call_tool`, so they do not flood the agent's context (ADR-0009) |
| 🧩 **Code mode** | The agent writes one JavaScript program that calls several tools in a sandbox, and only its result comes back (ADR-0010) |
| 🎟️ **Two ways to connect a client** | Static `go_` gateway tokens, or OAuth 2.1 grants issued after browser consent on your Google session |
| 👥 **Per-user isolation** | Every query is scoped to its owner, checked by cross-user integration tests (ADR-0004) |
| 🧾 **Audit and tracing** | An activity log of what ran, and OpenTelemetry traces from HTTP request to upstream call when one env var is set (ADR-0006) |
| 🖥️ **Web and terminal** | A Next.js management UI and a `gateos tui` terminal client with browser loopback login (ADR-0008) |

## 🧭 How it fits

```text
Browser (Next.js) ── management API ──┐
                                       ├──> GateOS (Axum, Rust) ──> PostgreSQL
MCP client (Claude, Cursor, …) ── /mcp ┘            │
                                                    └──> Upstream MCP servers
```

| Path | What it is |
|---|---|
| `apps/server` | Rust backend (Axum, SQLx, PostgreSQL) |
| `apps/web` | Next.js frontend |
| `apps/cli` | `gateos` client with a terminal UI (ratatui) over the management API |
| `docs/` | Architecture, ADRs, OpenAPI contract, deployment and development guides |
| `e2e/` | Playwright end-to-end suite |

## 🚀 Quick start

### On your own computer, without sign-in

```bash
make install-standalone                    # builds the `gateos` program (needs Rust and Node.js)
gateos standalone --open                   # web UI on http://127.0.0.1:8180
```

That is all: one program with the web UI and SQLite inside. No Docker, no `.env`, no Google
client. An MCP client on the same computer needs only the URL, no token:

```json
{ "mcpServers": { "gateos": { "url": "http://127.0.0.1:8180/mcp" } } }
```

Connections, their secrets (encrypted) and the activity log are in `~/.gateos`. Keep
`encryption.key` with the database: without it the saved secrets cannot be read. `--port` and
`--data-dir` change the defaults.

The server listens on 127.0.0.1 only and refuses requests from websites. Any program or other
user account **on this computer** can use the tools you connect: that is the price of having no
sign-in (ADR-0012).

### With accounts, for development

```bash
docker compose up -d postgres              # PostgreSQL on host port 15432
cp .env.example apps/server/.env           # set GATEOS_ENCRYPTION_KEY (openssl rand -base64 32)
make backend                               # http://127.0.0.1:8180, migrations run at boot
cd apps/web && npm install && npm run dev  # http://127.0.0.1:4300, proxies /api/v1 + /auth
```

Google SSO: set `GATEOS_GOOGLE_CLIENT_ID` / `GATEOS_GOOGLE_CLIENT_SECRET`
(redirect URI `http://127.0.0.1:4300/auth/google/callback`).

Production deployment: `docs/deployment.md`.

## 💻 Terminal UI

```bash
make install-standalone                    # installs the `gateos` program
gateos login                               # browser sign-in, token kept in the OS keychain
gateos tui                                 # dashboard, connections, explorer, gateway, activity
gateos connections                         # which connections work; also test, enable, disable, open <slug>
gateos activity                            # the latest calls of tools
```

`connections` and `activity` take `--json` for other programs.

`--server` / `GATEOS_URL` picks the web origin. Without them the CLI uses a running
`gateos standalone` on port 8180, which needs no login, else `http://127.0.0.1:4300`.
Login flow: ADR-0008.

## 🤖 Using the gateway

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

Multi-step tasks: set Tool exposure to **Code mode**. `tools/list` then returns
`gateos__search_tools`, which answers with TypeScript declarations, and
`gateos__run_code`, which runs a program such as
`return (await tools.github.list_issues({ state: "open" })).length;` in an embedded
QuickJS sandbox (ADR-0010). Each tool call inside it is checked and audited like a
direct call. The call lists its tools (`"tools": ["github__list_issues"]`), and the
program can reach no other, so you know what you approve.

## ✅ Quality gates

```bash
cd apps/server && cargo fmt --check && cargo clippy --all-targets --all-features -- -D warnings && cargo test
cd apps/web && npm run typecheck && npm run lint && npm run build
cd apps/cli && cargo fmt --check && cargo clippy --all-targets -- -D warnings
cd e2e && npx playwright test
```

Integration tests need `GATEOS_TEST_DATABASE_URL`; see `docs/development.md`.

## 🔒 Security

Upstream credentials are AES-256-GCM encrypted at rest; gateway tokens are
revocable and stored as hashes. Full model: `docs/architecture/security-model.md`
and `docs/architecture/threat-model.md`.

## 📄 License

[MIT](LICENSE)
