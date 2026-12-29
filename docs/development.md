# GateOS — Development Guide

## Environments

- `docker compose up -d postgres` — PostgreSQL 18 mapped to **host port 15432**
- Database URL: `postgres://gateos:gateos_dev_password@localhost:15432/gateos`
- Backend config comes from `apps/server/.env` (copy of `.env.example`) with `GATEOS_*` vars

## Backend

```bash
cd apps/server
cargo run                          # boot (embedded migrations run at startup)
cargo test                         # unit tests (no DB needed)
GATEOS_TEST_DATABASE_URL="postgres://gateos:gateos_dev_password@localhost:15432/gateos_test" cargo test
                                   # integration tests (real PostgreSQL + stub upstream)
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --check
```

Create the integration-test database once: `docker exec gateos-postgres-1 createdb -U gateos gateos_test`.

The controlled upstream for local testing lives at `scripts/dev-upstream-mcp.py`:

```bash
python3 scripts/dev-upstream-mcp.py 9090     # exposes alert_echo / sum tools
```

Virtual-server tests use `scripts/test-virtual-upstream.py <port> <mode>` with modes
`basic`, `shared`, `drift` (stateful, `POST /mutate` cycles schema changes), `hostile`,
and `hang`. Run the suite with:

```bash
GATEOS_TEST_DATABASE_URL="postgres://gateos:gateos_dev_password@localhost:15432/gateos_test" \
  cargo test --test virtual_servers
```

Fixtures are spawned by the tests on per-process free ports; stale stubs are harmless and
can be reaped with `pkill -f test-virtual-upstream.py`.

## Dev subsets

- `GATEOS_ALLOW_PRIVATE_NETWORKS=true` — allows http/localhost targets (development only!)
  and arbitrary ports for local stub servers.
- `GATEOS_ALLOWED_ORIGINS` — restrictive allowlist for /mcp Origin checks (expand for browser-based MCP clients).

## Frontend

```bash
cd apps/web
npm install
npm run dev        # http://localhost:4300, /api/v1 + /auth proxied to http://localhost:8180
npm run typecheck && npm run lint && npm run build
NEXT_PUBLIC_USE_MOCKS=true   # enables contract mock data without the backend
```

API types are generated from the OpenAPI contract:

```bash
cd apps/web
npx openapi-typescript ../../docs/contracts/openapi.yaml -o lib/api/openapi.d.ts
```

(Run this after any contract change; the contract is the single source shared by both agents.)

## CLI and terminal UI

```bash
cd apps/cli
cargo run -- login     # opens the browser at /auth/cli/authorize, waits on 127.0.0.1:<random port>
cargo run -- tui       # the terminal UI; `whoami` and `logout` are also available
cargo run -- --server https://gateos.example.com tui
make -C ../.. install-standalone # installs `gateos` into ~/.cargo/bin
```

The `gateos` client talks only to the management API with `Authorization: Bearer <session token>`
(ADR-0008). The token lives in the OS keychain under service `gateos`, account =
server origin. On macOS every rebuild changes the binary's signature, so the first run
after a rebuild shows a keychain prompt; choose "Always Allow" or run `login` again.

A release build holds the web UI, so it needs `make web-export` first (the Make targets do it). A
debug build reads `apps/web/out` while it runs.

## Standalone mode (ADR-0012)

```bash
make standalone                            # builds and runs `gateos standalone --open`
cd apps/server && cargo nextest run --features standalone  # the server tests on SQLite
make check-cli                             # format, lint and tests of the `gateos` program
```

- With the feature and no `GATEOS_TEST_DATABASE_URL`, the tests use SQLite files under `target/tmp`.
  With it, they use PostgreSQL. Run both after changing a query.
- Queries go through `platform::db`: PostgreSQL SQL, written once. Do not use casts, `make_interval`
  or other PostgreSQL-only syntax in them.
- A schema change needs a file in `migrations/` **and** one in `migrations-sqlite/`.

## End-to-end tests

The Playwright suite runs against an already-running stack (web :4300, server
:8180); it never boots the app. It needs a browser session token for a dev user
and the virtual-server fixture stubs are spawned by the spec itself:

```bash
cd e2e
GATEOS_E2E_SESSION_TOKEN="<session token>" npx playwright test
```

Ports can be overridden with `E2E_WEB_BASE` and `E2E_MCP_BASE` (both the web and
the server base URLs), matching the `playwright.config.ts` defaults.

## Testing the gateway manually

```bash
# seed a gateway credential (dev convenience) — or use the web UI
TOKEN=go_...  # from POST /api/v1/gateway/credentials (web UI) or DB seed
curl -s -X POST localhost:8180/mcp \
  -H "Authorization: Bearer $TOKEN" \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}'
# -> capture Mcp-Session-Id from response headers, then tools/list, tools/call
```

## Module map (backend)

- `src/platform/` — config, db, api_error, crypto (AES-GCM + tokens), ssrf, metrics, ratelimit, telemetry
- `src/modules/identity/`: Google OIDC, users, browser sessions, TUI loopback login (ADR-0008) (domain/application/infrastructure/interfaces)
- `src/modules/connections/` — connection CRUD + upstream rmcp client (`infrastructure/mcp_client.rs`)
- `src/modules/credentials/` — provider-credential encryption + gateway credentials
- `src/modules/catalog/` — capability snapshots, aggregated/live tool views
- `src/modules/gateway/` — /mcp handler, JSON-RPC models, session registry
- `src/modules/servers/` — virtual servers: lifecycle, capability mappings, scoped credentials,
  protocol projections and invocation resolution (ADR-0007)
- `src/modules/audit/` — append-only audit events

## Conventions

- Every tenant-owned repository function takes the owner id (ADR-0004); foreign ids are 404.
- Never log secrets, tokens, or tool arguments; audit `detail` carries ids/counts only.
- Security-sensitive files (crypto.rs, ssrf.rs, gateway/handler.rs, credentials/) require review in PRs.
