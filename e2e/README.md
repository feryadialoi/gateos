# Stein-Gate E2E suite (PLAN §18)

Playwright end-to-end tests against the running stack (web at http://localhost:3000,
server at http://localhost:8080). No webServer hook — start the stack yourself.

## Run

```sh
cd e2e
npm install              # once
npx playwright install chromium   # once
npx playwright test
```

## Authentication

Real sign-in is Google OIDC and cannot be automated. Tests authenticate API
calls by injecting the `sg_session` cookie. Token source, in priority order:

- env `STEIN_GATE_E2E_SESSION_TOKEN`
- file `/tmp/smoke_session_token` (smoke-test user feryadialoi@gmail.com)

With neither token, or when web is unreachable, tests SKIP with a clear
message. Scenario 1 is a canary: unauthenticated page load must land on the
Google sign-in screen.

## Scenarios (PLAN §18)

| # | Scenario | Where |
|---|----------|-------|
| 1 | User signs in | auth.spec.ts (unauthenticated redirect canary) |
| 2 | Adds MCP connection | lifecycle.spec.ts |
| 3 | Validates connection | lifecycle.spec.ts (bogus URL must fail validation) |
| 4 | Views discovered tools | lifecycle.spec.ts (GET /api/v1/tools) |
| 5 | Creates gateway credential | lifecycle.spec.ts |
| 6 | MCP client connects | lifecycle.spec.ts (POST :8080/mcp initialize) |
| 7 | MCP client executes authorized tool | lifecycle.spec.ts (tools/list + tools/call) |
| 8 | User revokes credential | lifecycle.spec.ts (DELETE) |
| 9 | Revoked credential is rejected | lifecycle.spec.ts (initialize → 401) |

## Safety

- Only creates resources named `e2e-…`, always deleted in afterAll/cleanup.
- Never touches the connected app `opencode`, its credential, or the
  `notion` / `feryadi-dev-cloudflare` connections.
- Raw gateway tokens are captured once in-memory and never asserted against.

## Quality gates

```sh
cd e2e && npm run typecheck      # e2e suite
cd ../apps/web
npm run typecheck && npm run lint && npm run build
```
