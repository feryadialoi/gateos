# Stein-Gate Development Progress

## Overall Status

Current Phase: 4 (core complete) — Phases 5–8 (polish, hardening, observability, deployment) remain
Overall Progress: ~55%

## Phase Summary

| Phase | Status | Progress |
|---|---|---|
| Phase 0 | DONE | 100% |
| Phase 1 | DONE | 100% |
| Phase 2 | DONE (backend verified; real Google round-trip pending live creds) | 90% |
| Phase 3 | DONE (backend verified live; UI pages built) | 90% |
| Phase 4 | DONE (backend verified live against stub upstream) | 85% |
| Phase 5 | POLISH PASS (UX flows verified by browser-driven QA; minor lint-clean pass) | 70% |
| Phase 6 | MOSTLY DONE (auth/IP rate limits, security headers, HTTP+origin+body caps, PKCE, threat-model states marked) | 85% |
| Phase 7 | PARTIAL (JSON logs, bounded-cardinality metrics; OTel export remaining) | 55% |
| Phase 8 | DONE (multi-stage Dockerfiles verified; compose deploy glibc fix; fresh-deploy curl walkthrough green) | 100% |

## Active Tasks

| ID | Task | Owner | Status |
|---|---|---|---|
| BE-001 | Backend foundation | Backend | DONE |
| BE-002 | Migrations (single initial schema, embedded via sqlx::migrate!) | Backend | DONE |
| BE-003 | Identity: OIDC + sessions | Backend | DONE (real-Google smoke pending) |
| BE-004 | Connections CRUD + crypto + discovery | Backend | DONE |
| BE-005 | Gateway /mcp runtime | Backend | DONE |
| QA-001 | Cross-tenant suite (API + gateway paths) | Backend | DONE (release-blocking gate green) |
| BE-006 | Live Google OIDC smoke test (needs real client id/secret) | Backend | TODO |
| FE-001 | Frontend foundation (Next.js 16, 9 pages, contract-typed client) | Frontend | DONE (build/lint/typecheck green) |
| FE-002..004 | real-backend wiring polish + Playwright e2e | Frontend | TODO (Phase 5/7) |
| DEP-001 | Production Dockerfiles + compose services | Orchestrator | TODO (Phase 8) |
| OBS-001 | OpenTelemetry export, request metrics complete | Backend | TODO (Phase 7) |

## Milestone (2026-10-18): full vertical verified with a real provider AND a real client

- Notion connected via provider OAuth (browser consent, encrypted tokens,
  MCP 2026-07-28 negotiation, 65 tools imported).
- OpenCode (coding agent) connected as an OAuth client: dynamic registration,
  SSO consent, rotating grant, tools live in the agent's namespace
  (`notion-972ca7__*` first tool call executed through gateway: notion-get-self).
- Audit: `client_app.authorized`, `gateway.tool_executed{tool, via}`; grant
  `last_used_at` tracking live.

## Phase 8 verification evidence (2026-10-18)

- `docker build -f apps/server/Dockerfile` → exit 0 (multi-stage, cache mounts, non-root runtime)
- `docker build -f apps/web/Dockerfile` → exit 0
- Full deploy profile stack boots: postgres healthy + server healthz/readyz/metrics/OAuth
  metadata + web 200 (connections, login)
- glibc runtime mismatch (rust-slim=trixie vs debian:12) found and fixed via debian:13 runtime

## Blockers

None blocking. Environment notes:
- Host port 15432 maps the compose PostgreSQL (5432/5433 collide with local services on this machine).

## Recent Decisions

- ADR-0001..0005 as listed in DECISIONS.md.
- tools/list is **live-first with per-connection snapshot fallback** (freshness without stale snapshots blocking).
- Dev-mode SSRF policy allows private networks + arbitrary ports only behind the explicit allow flag.

## Verification evidence (as executed)

- `cargo fmt --check` — clean
- `cargo clippy --all-targets --all-features` — 0 warnings
- `cargo test` — 27 unit + 2 gateway-protocol integration + 4 tenant-isolation integration, all pass (against real PostgreSQL in `stein_gate_test`)
- Live exercised: /healthz, /readyz, /metrics (bounded-cardinality labels), /auth/google/login failure path, /mcp auth (401), GET /mcp (405), version negotiation (400 + supported list), initialize → Mcp-Session-Id, tools/list (live namespaced), tools/call end-to-end via rmcp to scripts/dev-upstream-mcp.py (alert_echo, sum=42), notification → 202, DELETE → 204, session reuse → 400, revoked/missing token → 401
- Frontend: `npm run typecheck && npm run lint && npm run build` — all green (Next 16.4.2, TanStack Query, contract-generated types)

## Next Actions

1. Phase 6 security review closeout + rate-limit tuning + audit trail review.
2. Real Google OIDC smoke (env: GOOGLE_CLIENT_ID/SECRET) and web + backend integration walkthrough.
3. Phase 5 UX polish pass over the 9 pages against the live backend.
4. Phase 7: OpenTelemetry + JSON logs + Playwright e2e.
5. Phase 8: Dockerfiles (server, web), production compose, deployment docs.
