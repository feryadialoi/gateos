# Stein-Gate — Task Backlog

Format: each task has status/owner/description/deps/acceptance/validation/evidence. Evidence is only added when commands actually ran (PLAN §16).

## BE-001: Backend foundation
- Status: IN_PROGRESS — Owner: Backend
- Description: Cargo project in apps/server; config loading; Axum router; /healthz /readyz /metrics; tracing; error model; graceful shutdown.
- Acceptance: cargo build ok; health endpoints respond; metrics expose stein_gate_http_requests_total.
- Validation: cargo fmt --check; cargo clippy --all-targets --all-features -- -D warnings; cargo test.
- Evidence: see PROGRESS.md verification log (fmt/clippy/test gates + live curl runs)

## BE-002: Database migrations
- Status: IN_PROGRESS — Owner: Backend
- Description: SQLx PostgreSQL pool; embedded migrations: users, external_identities, browser_sessions, oauth_states, mcp_connections, connection_credentials, gateway_credentials, capability_snapshots, audit_events.
- Acceptance: migrations apply on a fresh DB; foreign keys and unique constraints present.
- Validation: docker compose up postgres + sqlx::migrate! at boot; integration test asserting migration success.
- Evidence: see PROGRESS.md verification log (fmt/clippy/test gates + live curl runs)

## BE-003: Identity (Google OIDC + sessions)
- Status: TODO — Owner: Backend
- Description: /auth/google/login + /auth/google/callback (state+PKCE+nonce, full ID token validation), session cookie issue/validate/revoke, /auth/logout, /api/v1/me, /api/v1/me/sessions DELETE, audit user.signed_in/out.
- Acceptance: full flow vs runtime-mutable Google issuer base URL (tests use stub IdP); expired/revoked/unauthed requests rejected; cross-user isolation.
- Validation: cargo test identity::.
- Evidence: see PROGRESS.md verification log (fmt/clippy/test gates + live curl runs)

## BE-004: Connections + credentials
- Status: TODO — Owner: Backend
- Description: connection CRUD endpoints (contract), AES-256-GCM credential store, gateway-credential endpoints, SSRF validator with DNS filtering, connection test + refresh via rmcp client against stub upstream, capability snapshots (catalog), aggregated /api/v1/tools, audit events.
- Acceptance: all contract endpoints implemented; secrets never returned; cross-user access 404; SSRF blocks private targets.
- Validation: cargo test (connections::, credentials::, platform::crypto, ssrf::) + integration tests incl. Alice/Bob suite.
- Evidence: see PROGRESS.md verification log (fmt/clippy/test gates + live curl runs)

## BE-005: Gateway /mcp runtime
- Status: TODO — Owner: Backend
- Description: Bearer auth + Origin validation + rate limit; initialize/version negotiation; Mcp-Session-Id registry (memory, TTL); JSON-RPC dispatcher (initialize, notifications/initialized → 202, ping, tools/list, tools/call); namespaced aggregation; upstream routing with ownership + timeouts; DELETE /mcp; GET → 405; metrics + audit.
- Acceptance: external MCP client can connect, list, execute; unknown version → 400 with supported list; revoked credential rejected; two-user isolation over protocol path.
- Validation: cargo test gateway:: (unit + protocol integration).
- Evidence: see PROGRESS.md verification log (fmt/clippy/test gates + live curl runs)

## FE-001: Frontend foundation
- Status: IN_PROGRESS — Owner: Frontend (parallel agent)
- Description: Next.js + TypeScript + Tailwind v4 + shadcn-style primitives + TanStack Query; typed client generated from docs/contracts/openapi.yaml (openapi-typescript); dark-mode-first Linear-like design tokens; app shell (sidebar, header), routes /login /dashboard /connections /gateway /explorer /activity /settings with real data wiring where backend endpoints exist and contract-based mock mode behind NEXT_PUBLIC_USE_MOCKS for development.
- Acceptance: npm run build; npm run lint; typecheck; pages render from contract types.
- Validation: npm run build && npm run lint && npx tsc --noEmit.
- Evidence: see PROGRESS.md verification log (fmt/clippy/test gates + live curl runs)

## FE-002..FE-004: covered by FE-001 slice then refinement in Phase 5.

## QA-001: Cross-tenant suite
- Status: TODO — Owner: Backend
- Alice/Bob: read/update/delete connections, credentials, gateway creds, tools exec, activity — all denied; both API and /mcp paths. Release-blocking.

## PL-001: Progress upkeep
- Status: ONGOING — Owner: Orchestrator
- Update PROGRESS.md/TASKS.md evidence after each verified command.
