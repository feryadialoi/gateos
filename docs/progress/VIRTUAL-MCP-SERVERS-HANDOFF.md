# Handoff: Virtual MCP Servers

## Outcome

Virtual MCP Servers are implemented end to end: per-user curated MCP endpoints
that expose a chosen subset of tools from the owner's existing connections, with
scoped credentials, OAuth grants, tenant isolation, schema-drift handling,
audit, metrics, a management UI, and automated tests.

Status at handoff:

- Backend: 55 tests green against real PostgreSQL (40 unit + 15 integration).
- `cargo clippy --all-targets --all-features -- -D warnings`: clean.
- `cargo fmt --check`: clean except the pre-existing diff in
  `apps/server/src/config.rs` (present before this feature; not touched).
- Web: `npm run typecheck`, `npm run lint`, `npm run build`: green.
- E2E: 3 virtual-server scenarios pass against a live stack.
- No commits were made. The working tree contains all changes.

## Architecture

Backend module `apps/server/src/modules/servers/`:

- `domain.rs`: entities, alias rules, canonical fingerprint, change
  classification, error mapping. No I/O.
- `infrastructure.rs`: owner-scoped SQL only. Every read/write takes the owner id.
- `application.rs`: `VirtualServersService` lifecycle, capability eligibility,
  mapping CRUD, validation, health, discovery projection, invocation resolution,
  scoped credential lifecycle.
- `interfaces.rs`: management HTTP routes under `/api/v1/virtual-servers`.

Runtime integration:

- `gateway/handler.rs`: scoped `tools/list` and `tools/call` branches, per-server
  endpoint path, denial audit, metric counters.
- `gateway/sessions.rs`: session scope is `(user, virtual_server)` so a session
  cannot be reused across servers.
- `gateway/clientauth.rs` + `oauth_server.rs`: credential/grant resolution carries
  an optional virtual server id, and the OAuth flow pins it at approval time.
- `credentials/mod.rs`: gateway credential creation and verification with an
  optional scope; legacy credentials have `NULL` scope.
- `connections/application.rs`: `catalog_entries` (live first, snapshot fallback)
  is shared by the global and virtual views.

## Request flows

Management:

1. User creates a draft server (name, slug, endpoint identifier).
2. Capability picker reads `GET /api/v1/virtual-servers/{id}/eligible-capabilities`,
   computed from the connection catalog with default aliases.
3. Mappings are added/renamed/enabled/removed. Conflicts are detected client-side
   and enforced by DB unique constraints plus domain validation.
4. `POST /validate` returns issues; `POST /activate` flips status when valid.
5. Credential creation returns the raw `go_` token exactly once.

Discovery (`tools/list`):

1. Bearer token resolves `(user, virtual_server)`.
2. Session is bound to that scope.
3. Each mapping is re-validated against the upstream catalog: matching
   fingerprint stays visible, structural change marks `schema_changed`, missing
   tool marks `upstream_missing`, disabled/stale mappings are omitted.
4. Audit `gateway.vs_discovered` with tool count; metric
   `gateos_mcp_virtual_discoveries_total{outcome}`.

Invocation (`tools/call`):

1. Public alias resolves to the stored `(connection_id, upstream_name)`.
2. Denials are sanitized and audited (`gateway.vs_denied`) without leaking
   upstream details.
3. `requires_confirmation` mappings are refused server-side.
4. Per-mapping request/response size ceilings and call timeout apply before the
   existing upstream path runs.

OAuth for MCP clients:

1. Consent lists the user's active virtual servers.
2. Approval records `virtual_server_id` on the grant (validated as owned/active).
3. Authorization code carries the scope; token issuance copies it; refresh keeps
   it unchanged.

## Database changes (migration `0005_virtual_servers.sql`)

- `virtual_servers`: id, owner, slug, name, description, status, endpoint
  identifier, version, timestamps. Owner-scoped unique slug and endpoint.
- `virtual_server_mappings`: server id, owner id (denormalized for scoping),
  connection id, upstream name, public name, title, description, policy fields,
  fingerprint, stale reason, enabled, timestamps. Unique public name per server.
- `gateway_credentials.virtual_server_id` (nullable; `NULL` = legacy global).
- `mcp_client_grants.virtual_server_id` (nullable).
- `mcp_client_auth_flows.virtual_server_id` (nullable).
- Indexes for owner listing, mapping lookup by server, and public resolution.

No data migration is required: all new columns are nullable and existing
credentials/grants behave exactly as before.

## API changes

All management endpoints are owner-scoped and return 404 for missing or foreign
ids, including list endpoints.

- `GET/POST /api/v1/virtual-servers`
- `GET/PATCH/DELETE /api/v1/virtual-servers/{id}`
  - PATCH requires `If-Match` with the current version: missing = 428, stale = 409.
  - Explicit `description: null` clears the description.
- `POST /api/v1/virtual-servers/{id}/activate`
- `POST /api/v1/virtual-servers/{id}/disable`
- `GET /api/v1/virtual-servers/{id}/eligible-capabilities`
- `GET/POST /api/v1/virtual-servers/{id}/mappings`
- `PATCH/DELETE /api/v1/virtual-servers/{id}/mappings/{mapping_id}`
  - PATCH accepts `accept_schema_change: true` to clear a stale reason.
- `GET/POST /api/v1/virtual-servers/{id}/credentials`
- `DELETE /api/v1/virtual-servers/{id}/credentials/{credential_id}`
- `GET /api/v1/virtual-servers/{id}/validate`
- `GET /api/v1/virtual-servers/{id}/setup`
- `GET /api/v1/virtual-servers/{id}/health`
- MCP endpoint: `POST /mcp/v/{endpoint_identifier}` (scope must match the
  credential; mismatch is a non-enumerating 401).

`docs/contracts/openapi.yaml` is the source of truth; `openapi.d.ts` is
regenerated from it.

## Security and tenant isolation

- Every repository call takes the owner id; foreign ids are 404, never 403.
- The virtual server comes from the credential, never from the request path,
  body, or headers. The path is only a lookup key and must match the scope.
- Sessions bind `(user, virtual_server)`; a replayed session id under another
  scope is rejected.
- Revocation is immediate: no auth cache, so the next request fails.
- Denials are sanitized and audited; audit detail carries ids and counts only,
  never tool arguments.
- Metrics never label by user, server, capability, or credential ids. The
  virtual namespace is the constant `virtual`; discovery uses bounded outcome
  labels.
- Stale mappings are excluded from discovery and cannot be invoked. Accepting a
  schema change is an explicit user action.

## Fixtures and tests

`scripts/test-virtual-upstream.py <port> <mode>`:

- `basic`: normal tool set.
- `shared`: duplicate upstream tool names for alias tests.
- `drift`: exposes `POST /mutate`, which changes the tool input schema.
- `hostile`: pathological names/descriptions.
- `hang`: never responds, to exercise the call deadline.

Integration suites live in `apps/server/tests/virtual_servers.rs` and use
per-process free-port allocation:

1. Full flow: create, curate, activate, credential, discover, invoke, remove,
   revoke, legacy global credential compatibility.
2. Cross-tenant isolation over HTTP and MCP, including path hopping and smuggled
   connection ids.
3. Schema drift: stale marking, review, accept, automatic restoration.
4. Guards: snapshot prerequisite, per-mapping timeout, `requires_confirmation`,
   disabled connection/mapping/server, 428 and 409 version handling, explicit
   description clearing.
5. Hostile metadata: long/odd names and injection text stay inert.

E2E (`e2e/virtual-servers.spec.ts`) covers curate, discover, invoke, remove,
revoke, drift accept, and guessed-id 404s. It spawns its own fixture stubs.
Ports are overridable with `E2E_WEB_BASE` and `E2E_MCP_BASE`.

Exact verification commands and results:

```text
GATEOS_TEST_DATABASE_URL="postgres://gateos:gateos_dev_password@localhost:15432/gateos_test" cargo test
40 unit + 2 client_oauth + 2 gateway_protocol + 1 live_provider_smoke
+ 1 provider_oauth + 4 tenant_isolation + 5 virtual_servers = 55 passed, 0 failed

cargo clippy --all-targets --all-features -- -D warnings
clean

cd apps/web && npm run typecheck && npm run lint && npm run build
green

cd e2e && npx tsc --noEmit
green

GATEOS_E2E_SESSION_TOKEN="<dev session>" \
  E2E_WEB_BASE=http://localhost:4400 \
  E2E_MCP_BASE=http://127.0.0.1:8280 \
  npx playwright test virtual-servers.spec.ts
3 passed
```

The e2e run above used a second local stack on ports 4400/8280 so the developer's
running instance was left untouched. `docs/development.md` documents the default
4300/8180 flow.

## Frontend

- `/virtual-servers`: list with loading/empty/error states.
- `/virtual-servers/new`: five-step wizard (details, capabilities, policies,
  review/validate, activate plus one-time credential reveal). Draft saving is
  supported; schema preview and alias conflict checks are client-side with server
  enforcement.
- `/virtual-servers/[id]`: Overview, Capabilities (add/rename/enable/review
  schema/remove), Access (one-time reveal, revoke), Activity (filtered from
  `/api/v1/activity`), Settings.
- Consent page lets the user pin an MCP client grant to one virtual server.
- Sidebar and header create shortcut.

## Backward compatibility

- Credentials and grants created before this feature have a `NULL` scope and see
  the global `/mcp` view exactly as before.
- `/mcp` behavior is unchanged for unscoped callers.
- Existing connections, catalog snapshots, and OAuth flows are untouched.
- No endpoint paths or response shapes were changed except newly added fields.

## Known limitations

- Runtime projections expose tools only. `capability_kind` is constrained to
  `tool`; resources and prompts are deliberately deferred.
- Staleness is computed on discovery (and on validate), not by a background job.
  A mapping can remain visibly fresh until the next discovery pass; invocation
  always re-resolves and refuses stale mappings.
- Upstream tools are routed by name. A rename that keeps an identical schema is
  indistinguishable from the old tool and will not be flagged.
- `GET /health` verifies the server/connection state but does not probe the
  upstream synchronously; `reachable` is reported as `null`.
- Discovery for a disabled server is a successful empty listing (transport-level
  allow) with a denial audit event; it is not a transport error.
- The e2e accessibility/keyboard pass is manual. Google OIDC sign-in cannot be
  automated, so the suite injects a dev session.
- Pre-existing `config.rs` formatting drift is left untouched to avoid unrelated
  diffs.

## Risks and follow-ups

- If two upstream tools share a name across connections, default aliases differ by
  connection slug. Explicit aliases are validated server-side; keep the unique
  constraint when changing schema.
- OAuth refresh keeps the original scope by design. Changing a grant's virtual
  server requires re-consent, which is intentional.
- A future background reconciler could mark drift proactively and emit an alert.

## Where to continue

- ADR: `docs/adr/0007-virtual-mcp-servers.md`.
- Progress and evidence: `docs/progress/VIRTUAL-MCP-SERVERS.md`.
- Backend: `apps/server/src/modules/servers/`, `apps/server/src/modules/gateway/`.
- Schema: `apps/server/migrations/0005_virtual_servers.sql`.
- Contract: `docs/contracts/openapi.yaml`.
- UI: `apps/web/app/(app)/virtual-servers/`, `apps/web/lib/queries.ts`,
  `apps/web/lib/api/client.ts`.
- Tests: `apps/server/tests/virtual_servers.rs`,
  `scripts/test-virtual-upstream.py`, `e2e/virtual-servers.spec.ts`.

Suggested next feature: expose resources and prompts through virtual servers by
relaxing the `capability_kind` constraint and extending the fingerprint to cover
their descriptors, then add a background drift reconciler.
