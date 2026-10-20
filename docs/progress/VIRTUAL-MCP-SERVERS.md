# Virtual MCP Servers — Feature Progress

Status codes: DONE (evidence linked) | IN_PROGRESS | TODO.

## 1. Discovery

- [x] Repository instructions read (PLAN.md, README.md, apps/web/AGENTS.md, docs/development.md)
- [x] Current auth + principal model traced (`gateway/handler.rs:223-254`, `clientauth.rs`, `credentials/mod.rs`)
- [x] Tenant isolation mechanism traced (ADR-0004 owner-scoped repos; test suite `tenant_isolation.rs`)
- [x] Connection model + capability snapshots traced (`connections/*`, `catalog/mod.rs`)
- [x] Downstream MCP endpoint traced (ADR-0005; sessions bind user only)
- [x] Client credential model traced (go_ static tokens, gom_ OAuth grants; neither scoped today)
- [x] Migration conventions documented (0001-0004)
- [x] API contract + frontend type generation convention confirmed (`docs/contracts/openapi.yaml`, `openapi-typescript`)
- [x] Testing conventions confirmed (`tests/common/mod.rs`, GATEOS_TEST_DATABASE_URL, python stub upstream)
- [x] Baseline: cargo clippy clean; cargo test 43/43 green; web typecheck+lint green (evidence: session log 2026-10-19)

## 2. ADR and contract

- [x] ADR-0007 Virtual MCP Servers (naming rules, scope model, fingerprint model) — docs/adr/0007-virtual-mcp-servers.md
- [x] Threat-model update: virtual-server section — docs/architecture/threat-model.md
- [x] OpenAPI contract: /api/v1/virtual-servers* paths + schemas — docs/contracts/openapi.yaml

## 3. Domain and migration

- [x] Migration 0005_virtual_servers.sql (tables, FKs, unique constraints, credentials/grants scope columns)
- [x] Domain layer: servers/domain.rs (types, naming normalization + reserved names, fingerprint, change classification)
- [x] Infrastructure: servers/infrastructure.rs (owner-scoped repos)
- [x] Application: servers/application.rs (CRUD, activate transaction, mappings CRUD, scoped resolution)

## 4. Backend API

- [x] Virtual server CRUD + lifecycle endpoints
- [x] Eligible capabilities + mappings endpoints
- [x] Scoped credentials create/list/revoke (single-use reveal preserved)
- [x] Validate + setup instructions + health endpoints
- [x] Optimistic concurrency (version + If-Match) on virtual server PATCH

## 5. MCP runtime routing

- [x] Caller scope resolution (credential/grant → optional virtual server)
- [x] Session binding includes virtual-server scope
- [x] tools/list virtual branch (only enabled mappings, stale excluded)
- [x] tools/call virtual branch (stored mapping routing, reuses existing upstream path)
- [x] /mcp/v/{endpoint_id} path + scope-must-match check
- [x] OAuth consent: optional virtual-server restriction on client grants
- [x] Metrics + audit events for virtual path (discovery allow/error counter,
      `gateway.vs_discovered`, `gateway.vs_denied`; gauges
      `gateos_virtual_servers_active` and `gateos_virtual_stale_mappings`)

## 6. Frontend

- [x] Contract types regenerated (openapi.d.ts)
- [x] Virtual server list page with loading/empty/error states
- [x] Guided creation wizard (draft save, picker, conflict resolution, policies, review, credential reveal)
- [x] Detail page (Overview, Capabilities, Access, Settings tabs + activity link)
- [x] One-time credential reveal (copy + explicit ack)
- [x] Sidebar/header navigation

## 7. Fixtures

- [x] scripts/test-virtual-upstream.py (scenario-based stub: dupe tools, schema change, stale, hang, invalid names)
- [x] Tenant fixtures Alice/Bob in integration tests

## 8. Security tests

- [x] Cross-user isolation tests (management API + MCP protocol paths)
- [x] Credential scope pinning tests (path/body/header tricks rejected)
- [x] Revocation consistency tests (MCP path)

## 9. E2E

- [x] e2e/virtual-servers.spec.ts (create → discover → invoke → remove → revoke → isolation)

## 10. Documentation

- [x] README gateway section (virtual servers)
- [x] docs/development.md test instructions
- [x] ADR + threat model (above)

## 11. Final verification

- [x] cargo fmt (note: pre-existing config.rs diff unrelated to feature; feature
      files formatted)
- [x] cargo clippy -D warnings — clean
- [x] cargo test with real PostgreSQL — 55 passed, 0 failed (40 unit + 15
      integration; exact per-suite counts in the handoff report)
- [x] web typecheck + lint + build green
- [x] e2e suite — 3 virtual-server scenarios passed against a live stack
      (4400/8280, dev session injected); `npx tsc --noEmit` green

Handoff report: docs/progress/VIRTUAL-MCP-SERVERS-HANDOFF.md
