# ADR-0007: Virtual MCP Servers — Curated Projections Over Owned Connections

## Status
Accepted

## Context
A gateway credential today exposes every enabled connection of its owner uniformly at `/mcp`.
Users need curated subsets: an "Engineering" server combining GitHub + Linear + Notion tools,
a "Production Read-Only" server exposing only safe read tools. Different MCP clients should see
different subsets of the same upstream connection without duplicating the connection.

## Requirements
- A virtual server belongs to exactly one user and may reference only that user's connections.
- Public capability names are stable, collision-safe within a virtual server, and map to stored
  route mappings — never parsed as the sole routing truth.
- A downstream client authorizes one explicit virtual server (or nothing, for the legacy global path).
- Discovery and invocation each enforce ownership and current state, server-side.
- Upstream schema changes are detected deterministically; a stale mapping can never silently
  invoke a different upstream capability.

## Alternatives
1. **Parallel `/mcp/{user}/{vs}` path with path-based authorization** — the path would become an
   authorization input; body/header/ID forgery and ID-guessing classes follow. Rejected: the
   endpoint must never widen a credential's stored scope.
2. **Virtual servers as first-class connections** (fake server_url) — overload of the connection
   model; reuses upstream клиент machinery incorrectly and loses the "subset of existing
   connection" property. Rejected.
3. **Scope column on existing credentials + stored mappings (chosen).** Extends the two existing
   credential schemes (`go_`, `gom_`) with an optional `virtual_server_id`; no new token format,
   no parallel auth path. Endpoints `/mcp` and `/mcp/v/{endpoint_id}` both work; the path is a
   lookup key, never an authority.

## Evidence
- PLAN.md §5.3 demands deterministic namespacing with stable internal identifiers; the existing
  `{connection_slug}__{tool}` scheme (ADR-0005) already satisfies the naming grammar and is
  reused for generated aliases.
- PLAN.md §7.2: credentials must be hashed, revocable, scope-bearing. The scope that exists in
  the data model today is implicit ("everything"); making it explicit and optional is the
  minimal addition that satisfies both global (legacy) and per-server clients.
- Errors: `platform::ApiError` and `RpcError` already separate sanitization from resolution;
  per-caller scoping reuses them unchanged.

## Trade-offs
- Mappings are name-based within a chosen upstream connection (`(connection_id, upstream_name)`
  is the immutable routing key). Upstream capabilities have no cross-restart immutable IDs in
  the catalog; a fingerprint (SHA-256 over canonical `{name, inputSchema}` JSON) detects
  semantic change. Name-reuse by an upstream with an *identical* schema is indistinguishable
  from the original tool and is accepted — this matches what the global gateway already does.
- A stale/disabled mapping is excluded from tools/list and returns a sanitized
  `tool_execution` error on call. There is no per-invocation fingerprint check (it would double
  upstream latency); change detection occurs on every virtual tools/list and on refresh.
- One consistency window: zero. Mappings, scopes, and credential revocation are read
  authoritatively from PostgreSQL on every request (no auth cache exists in GateOS).

## Decision
1. **Data model**: `virtual_servers` (owner FK, slug, status `draft|active|disabled|deleting`,
   opaque `endpoint_identifier`, `version` for optimistic concurrency) and
   `virtual_server_mappings` (FK to virtual server + owned connection, capability kind, public
   name, enabled, requires_confirmation, timeout/size limits, policy config, accepted and
   last-seen schema fingerprints, stale reason). `virtual_server_id nullable` added to
   `gateway_credentials` and `mcp_client_grants`.
2. **Authorization**: `AuthedCaller` carries `virtual_server: Option<Uuid>`. NULL = legacy
   global behavior (all owned connections, byte-for-byte compatible). A scoped caller can only
   see and invoke that server's enabled mappings. The optional path `/mcp/v/{endpoint_id}`
   must match the caller's scope; any attempt to reach a different server returns a
   non-enumerating 401/403. Sessions bind `(user_id, virtual_server_scope)`.
3. **Naming**: default alias `{connection_slug}__{upstream_name}` via the existing
   `sanitize_tool_part`; explicit aliases must match `^[a-z0-9]([a-z0-9_-]{0,63}[a-z0-9])$`,
   be 1..=64 chars after normalization (`NFKC` → lowercase → `[a-z0-9_-]`), be unique within
   one virtual server, and not collide with reserved names (`initialize`, `ping`,
   `notifications/*`, `tools/*`, `resources/*`, `prompts/*`, `sampling/*`, `roots/*`, `mcp`,
   `gateos`, `completion`, `completion/*`, `logging`, and names that collapse to them after
   normalization). Uniqueness is enforced by DB constraint *and* domain pre-check.
4. **Schema change classification** (deterministic, pre-Jev / never bypassed):
   - recomputed fingerprint differs only in `description`/`title` → cosmetic, recorded,
     mapping stays serving;
   - `inputSchema`/`name`/fingerprint structural difference → mapping marked
     `stale ('schema_changed')`, excluded from discovery, invocations rejected;
   - upstream capability missing from snapshot and live listing → `stale ('upstream_missing')`.
   The user resolves stale mappings via the management API (accept new schema, disable, remove).
5. **Runtime**: the virtual branch of the gateway dispatches through the *same* upstream
   invocation path (credential resolution → SSRF-pinned client cache → timeouts → sanitized
   errors → audit/metrics). No second routing implementation.

## Consequences
- Existing global credentials and grants keep working unchanged (`virtual_server_id IS NULL`).
- MCP clients can be restricted to a virtual server via a created credential; OAuth (gom_)
  grants can optionally be limited at consent time.
- tools/resources/prompts: mappings carry `capability_kind`, but the runtime exposes `tool`
  kind only; the dispatcher already answers `resources/*`/`prompts/*` with `method_not_found`
  (ADR-0005 matrix). Storage and UI are ready; enabling those kinds is a dispatcher extension,
  not a model change.

## Validation
- Unit tests: normalization, reserved names, collision, fingerprint, classification.
- Integration tests `tests/virtual_servers.rs`: discovery subsets, alias routing, stale/disabled
  handling, revocation, cross-user isolation (API + protocol), schema-change flow.
- e2e `e2e/virtual-servers.spec.ts`: create → discover → invoke → revoke → isolation.
