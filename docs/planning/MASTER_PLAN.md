# Stein-Gate — Master Plan

Status summary and phase plan. Track execution in PROGRESS.md / TASKS.md; decisions in DECISIONS.md and docs/adr/.

## Phases

| Phase | Scope | Owner split | Status |
|---|---|---|---|
| 0 Discovery & Architecture | spec research, ADRs, threat model, contracts, domain model | Orchestrator | DONE |
| 1 Foundation | Rust/Axum/SQLx skeleton, health, migrations; Next.js skeleton, design tokens, app shell; docker-compose | Backend + Frontend | IN_PROGRESS |
| 2 Identity & Auth | Google OIDC, sessions, middleware; login page, authenticated shell | Backend + Frontend | TODO |
| 3 MCP Connection Management | connection domain+CRUD, credential encryption, testing, discovery; connections UI + wizard | Backend + Frontend | TODO |
| 4 MCP Gateway Runtime | /mcp endpoint, sessions, namespacing, upstream routing (rmcp); gateway credential UI + explorer | Backend + Frontend | TODO |
| 5 Frontend Experience | polish, empty/loading/error states, responsive, a11y | Frontend | TODO |
| 6 Security & Reliability | threat-model closeout, SSRF tests, limits, rate limits, secrets audit | Backend | TODO |
| 7 Observability & Testing | metrics, structured logs, integration/contract tests, Playwright | Backend + Frontend | TODO |
| 8 Deployment & Docs | production Dockerfiles, deployment guide, client config examples | Orchestrator | TODO |

## Phase 0 outcome (2026-10-17)

- ADR-0001 Rust backend (verified: rmcp is Tier 1, 3.5.1, Oct 2026).
- ADR-0002 Google OIDC + server-side opaque sessions + hashed gateway tokens.
- ADR-0003 Streamable HTTP only; downstream initialize-based (2025-03-26/2025-06-18/2025-11-25).
- ADR-0004 scoped queries now, RLS later.
- ADR-0005 hand-rolled downstream JSON-RPC, rmcp upstream clients.
- docs/contracts/openapi.yaml defines the management API shared by both agents.
- Threat model documented with accepted residuals (provider OAuth lifecycle deferred, RLS deferred, 2026-07-28 native lifecycle deferred).

## Vertical slice order (implementation)

Build in slices that each end runnable:

1. Phase 1: backend boots, /healthz + /metrics, DB migrations; frontend installs and renders shell.
2. Phase 2: OIDC round-trip (stub provider in tests) then real Google.
3. Phase 3: connections CRUD + AES-GCM credentials + test/refresh against stub MCP server in tests.
4. Phase 4: /mcp session + tools/list + tools/call with stub upstream; gateway credential issue/revoke.
5. Phases 5–8 harden, observe, deploy.
