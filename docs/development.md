# Stein-Gate — Development Guide

## Environments

- `docker compose up -d postgres` — PostgreSQL 18 mapped to **host port 15432**
- Database URL: `postgres://stein_gate:stein_gate_dev_password@localhost:15432/stein_gate`
- Backend config comes from `apps/server/.env` (copy of `.env.example`) with `STEIN_GATE_*` vars

## Backend

```bash
cd apps/server
cargo run                          # boot (embedded migrations run at startup)
cargo test                         # unit tests (no DB needed)
STEIN_GATE_TEST_DATABASE_URL="postgres://stein_gate:stein_gate_dev_password@localhost:15432/stein_gate_test" cargo test
                                   # integration tests (real PostgreSQL + stub upstream)
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --check
```

Create the integration-test database once: `docker exec stein-gate-postgres-1 createdb -U stein_gate stein_gate_test`.

The controlled upstream for local testing lives at `scripts/dev-upstream-mcp.py`:

```bash
python3 scripts/dev-upstream-mcp.py 9090     # exposes alert_echo / sum tools
```

## Dev subsets

- `STEIN_GATE_ALLOW_PRIVATE_NETWORKS=true` — allows http/localhost targets (development only!)
  and arbitrary ports for local stub servers.
- `STEIN_GATE_ALLOWED_ORIGINS` — restrictive allowlist for /mcp Origin checks (expand for browser-based MCP clients).

## Frontend

```bash
cd apps/web
npm install
npm run dev        # http://localhost:3000, /api/v1 + /auth proxied to http://localhost:8080
npm run typecheck && npm run lint && npm run build
NEXT_PUBLIC_USE_MOCKS=true   # enables contract mock data without the backend
```

API types are generated from the OpenAPI contract:

```bash
npx openapi-typescript ../docs/contracts/openapi.yaml -o lib/api/openapi.d.ts
```

(Run this after any contract change; the contract is the single source shared by both agents.)

## Testing the gateway manually

```bash
# seed a gateway credential (dev convenience) — or use the web UI
TOKEN=sg_...  # from POST /api/v1/gateway/credentials (web UI) or DB seed
curl -s -X POST localhost:8080/mcp \
  -H "Authorization: Bearer $TOKEN" \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}'
# -> capture Mcp-Session-Id from response headers, then tools/list, tools/call
```

## Module map (backend)

- `src/platform/` — config, db, api_error, crypto (AES-GCM + tokens), ssrf, metrics, ratelimit, telemetry
- `src/modules/identity/` — Google OIDC, users, browser sessions (domain/application/infrastructure/interfaces)
- `src/modules/connections/` — connection CRUD + upstream rmcp client (`infrastructure/mcp_client.rs`)
- `src/modules/credentials/` — provider-credential encryption + gateway credentials
- `src/modules/catalog/` — capability snapshots, aggregated/live tool views
- `src/modules/gateway/` — /mcp handler, JSON-RPC models, session registry
- `src/modules/audit/` — append-only audit events

## Conventions

- Every tenant-owned repository function takes the owner id (ADR-0004); foreign ids are 404.
- Never log secrets, tokens, or tool arguments; audit `detail` carries ids/counts only.
- Security-sensitive files (crypto.rs, ssrf.rs, gateway/handler.rs, credentials/) require review in PRs.
