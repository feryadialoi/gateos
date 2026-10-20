# GateOS — Domain Model

## Distinct concepts (never conflated)

| Concept | Lifetime | Storage |
|---|---|---|
| User | Permanent | `users` |
| External identity (Google `sub`) | Permanent | `external_identities` |
| Browser session | 7 days sliding, revocable | `browser_sessions` (token hash) |
| OAuth flow state | 10 minutes | `oauth_states` |
| MCP connection | Until deleted by owner | `mcp_connections` |
| Provider credential | Lifecycle of connection | `connection_credentials` (AES-GCM ciphertext) |
| Gateway credential | Owner-managed, revocable/expirable | `gateway_credentials` (SHA-256 verifier, optional virtual-server scope) |
| Virtual server | Until deleted by owner | `virtual_servers` |
| Virtual capability mapping | Until removed by owner | `virtual_server_mappings` |
| MCP capability snapshot | Refreshed by owner / discovery | `capability_snapshots` |
| MCP protocol session | Ephemeral (24h TTL, memory) | in-memory registry |
| Audit event | Permanent | `audit_events` |

## Aggregates

### User (identity)
- `id: Uuid`, `email` (unique, citext), `display_name`, `avatar_url`, timestamps.
- Linked 1..n `ExternalIdentity { provider, subject }` — uniqueness `(provider, subject)`.
- Rule: identity match determines the user; email is never proof of identity.

### Connection (connections)
- `id`, `owner_user_id`, `slug` (stable, unique per owner, `[a-z0-9][a-z0-9-]{0,62}`), `display_name`,
  `description`, `server_url`, `transport_type` (`streamable_http`), `auth_type` (`none|bearer`),
  `status` (`active|disabled`), `enabled: bool`, `last_connected_at`, timestamps.
- `slug` is assigned at creation from the display name suffix (collision → random 6-char suffix)
  and **never changes on rename** — it is the external tool-namespace key.
- Invariants: `server_url` must pass SSRF policy at save/test time (dev flag may allow private addrs);
  auth types are extensible (OAuth to providers deferred — tracked in BLOCKERS).
- Status `active` does not imply reachable; liveness is only claimed with `last_connected_at`.

### ConnectionCredential (credentials + connections)
- 1:1 with connection: `ciphertext` (`v1`, key_id, AES-256-GCM nonce+ct+tag, base64), `key_id`.
- Secret material (`bearer` token) never leaves the encrypted envelope except decrypted in-memory
  for an upstream request; never serialised into API responses, logs, or errors.

### GatewayCredential (credentials)
- `id`, `owner_user_id`, `owner_connection_policy`: `virtual_server_id?` — `NULL` = legacy access
  to all enabled owned connections; `Some` = pinned to exactly that virtual server,
- `name`, `token_prefix` (first 8 chars, display), `token_hash` (SHA-256 hex, unique),
  `expires_at?`, `revoked_at?`, `last_used_at`.
- Token format: `go_` + 32 CSPRNG bytes base64url (43 chars). Shown once at creation.

### VirtualServer (servers)
- `id`, `owner_user_id`, `slug` (unique per owner), `name`, `description?`,
  `status` (`draft|active|disabled|deleting`), `endpoint_identifier` (opaque stable id used in
  `/mcp/v/{endpoint_identifier}`), `version` (optimistic concurrency), timestamps.
- Invariants: owned by exactly one user; activation requires at least one valid mapping;
  endpoint identifiers and user-supplied ids are never authorization primitives.

### VirtualServerMapping (servers)
- `id`, `virtual_server_id`, `owner_user_id`, `connection_id` (same owner),
  `capability_kind` (`tool` today), `upstream_name` (immutable routing key within the connection),
  `public_name` (client-facing, unique per server), `enabled`, `requires_confirmation`,
  `timeout_ms?`, request/response byte ceilings, `policy_config`,
  `accepted_schema_fingerprint`, `last_seen_schema_fingerprint`, `accepted_input_schema?`,
  `stale_reason?` (`schema_changed|upstream_missing`), timestamps.
- Invariant: the routing key is `(connection_id, upstream_name)`; the public name never selects
  another connection and never silently resolves to a renamed capability.

### CapabilitySnapshot (catalog)
- `id`, `connection_id`, `server_name`, `server_version`, `tools[]`, `resources[]`, `prompts[]`, `captured_at`.
- Snapshot is authoritative for the Explorer UI and the fallback for `/mcp` tools/list when an
  upstream is transiently unreachable.

### AuditEvent (audit)
- `id`, `user_id`, `action`, `resource_type?`, `resource_id?`, `detail` (bounded JSONB — no secret material),
  `created_at`.
- Actions: `user.signed_in`, `user.signed_out`, `connection.created|updated|deleted|enabled|disabled|tested|refreshed`,
  `virtual_server.created|updated|activated|disabled|deleted|mapping_added|mapping_updated|mapping_removed|credential_created|credential_revoked`,
  `gateway_credential.created|revoked`, `gateway.tool_executed` (tool name only),
  `gateway.vs_denied` (denial reason, no payloads).

## Value objects & rules

- `ServerUrl`: https by default; http only for explicitly dev-allowed private hosts; validated by SSRF policy.
- `ToolName(ns, name)`: upstream tool names sanitized to `[a-zA-Z0-9_-]{1,64}`; external name
  `{slug}__{name}` — deterministic; after sanitization, collisions get a deterministic `_N` suffix
  ordered by (connection id, tool name); renames of connections do not remap tool names.
- `PublicName` (virtual servers): explicit aliases must match `^[a-z0-9]([a-z0-9_-]{0,63}[a-z0-9])$`,
  contain no `__` (reserved namespace separator), and must not equal a reserved protocol name.
  Auto-generated defaults reuse `{connection-slug}__{upstream-name}` (max 200 chars); an alias is
  stable until deliberately changed and unique within one virtual server (DB constraint).
- `SchemaFingerprint`: SHA-256 over canonical JSON `{name, inputSchema}`. Equal fingerprints are
  cosmetic-compatible; a mismatch is a structural change and marks the mapping stale.
  Descriptions/titles never enter the fingerprint.
- `SessionToken`, `GatewayToken`: opaque, 256-bit CSPRNG; compared via hash lookup.
- Ownership rule: **every** read/write of a tenant-owned aggregate requires the principal's user id,
  enforced at the repository layer and asserted by cross-tenant tests.

## Module responsibilities

- identity: OIDC flow, user provisioning, session issue/validate/revoke.
- connections: connection CRUD, validation & discovery use cases (calls catalog + credentials).
- credentials: envelope encrypt/decrypt, gateway token generation/verification (called by identity? no — gateway authn lives in gateway; verification helper lives in credentials).
- gateway: /mcp transport + JSON-RPC + upstream routing (consumes connections, credentials, catalog, audit).
- servers: virtual-server lifecycle, capability mappings, scoped credentials, discovery projections and invocation resolution (ADR-0007).
- catalog: snapshot persistence and queries.
- audit: append + scoped query.
