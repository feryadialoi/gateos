# ADR-0004: Multi-Tenant Isolation — Scoped Queries First, RLS as Defense-in-Depth Later

## Status
Accepted

## Context
Every MCP connection, credential, gateway credential, capability snapshot, and audit event is owned by exactly one user. Cross-user access must be impossible. PostgreSQL Row-Level Security (RLS) is a candidate additional enforcement layer.

## Requirements
- Authorization enforced in the backend application layer, never only in the frontend.
- Database queries scoped to the authenticated principal.
- Keep operational complexity low for a 1–3 person team (KISS).

## Alternatives
1. **RLS from day one** — requires per-request `SET LOCAL app.user_id` on pooled connections, careful transaction management with SQLx, and policy maintenance across every table; connection-pool interaction is a known source of subtle bugs.
2. **Application-layer scoping only** — every repository query filters by `owner_user_id`; ownership re-checked on single-resource fetches.
3. **Scoped queries now + RLS later as defense-in-depth (chosen).**

## Evidence
- Jev (2026-10-17): 0.79 agreement for scoped-queries-first with RLS deferred.
- Multi-tenant isolation tests (Alice/Bob) provide continuous verification of the application-layer guarantee; RLS adds a second layer later without changing application code.

## Trade-offs
- A missing `owner_user_id` predicate in a single query would leak data — mitigated by: (a) repository functions taking `owner: UserId` as a mandatory parameter, (b) integration tests covering every cross-user access path, (c) code review checklist. RLS remains the roadmap item to eliminate this class of bug outright.

## Decision
- All tenant-owned tables carry `owner_user_id` (or `user_id`) FK with indexes on `(owner, …)`.
- Repository APIs require the owner id; no "by id only" tenant-owned lookups exist.
- RLS adoption is deferred and tracked in the roadmap (enable with `app.user_id` session variable set per transaction, policies on tenant tables, forced RLS for the app role).

## Consequences
- Simpler connection pooling and transaction code now.
- The multi-tenant integration test suite is a release-blocking quality gate (PLAN §18).

## Validation
- `tests/` integration suite: Alice cannot read/update/delete/execute Bob's connections, credentials, gateway credentials, capability snapshots, or audit events; via both management API and gateway protocol paths.
