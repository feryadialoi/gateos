# Stein-Gate — Domain Model

## Distinct concepts (never conflated)

| Concept | Lifetime | Storage |
|---|---|---|
| User | Permanent | `users` |
| External identity (Google `sub`) | Permanent | `external_identities` |
| Browser session | 7 days sliding, revocable | `browser_sessions` (token hash) |
| OAuth flow state | 10 minutes | `oauth_states` |
| MCP connection | Until deleted by owner | `mcp_connections` |
| Provider credential | Lifecycle of connection | `connection_credentials` (AES-GCM ciphertext) |
| Gateway credential | Owner-managed, revocable/expirable | `gateway_credentials` (SHA-256 verifier) |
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
- `id`, `owner_user_id`, `owner_connection_policy`: MVP scope = all of the user's enabled connections,
- `name`, `token_prefix` (first 8 chars, display), `token_hash` (SHA-256 hex, unique),
  `expires_at?`, `revoked_at?`, `last_used_at`.
- Token format: `sg_` + 32 CSPRNG bytes base64url (43 chars). Shown once at creation.

### CapabilitySnapshot (catalog)
- `id`, `connection_id`, `server_name`, `server_version`, `tools[]`, `resources[]`, `prompts[]`, `captured_at`.
- Snapshot is authoritative for the Explorer UI and the fallback for `/mcp` tools/list when an
  upstream is transiently unreachable.

### AuditEvent (audit)
- `id`, `user_id`, `action`, `resource_type?`, `resource_id?`, `detail` (bounded JSONB — no secret material),
  `created_at`.
- Actions: `user.signed_in`, `user.signed_out`, `connection.created|updated|deleted|enabled|disabled|tested|refreshed`,
  `gateway_credential.created|revoked`, `gateway.tool_executed` (tool name only).

## Value objects & rules

- `ServerUrl`: https by default; http only for explicitly dev-allowed private hosts; validated by SSRF policy.
- `ToolName(ns, name)`: upstream tool names sanitized to `[a-zA-Z0-9_-]{1,64}`; external name
  `{slug}__{name}` — deterministic; after sanitization, collisions get a deterministic `_N` suffix
  ordered by (connection id, tool name); renames of connections do not remap tool names.
- `SessionToken`, `GatewayToken`: opaque, 256-bit CSPRNG; compared via hash lookup.
- Ownership rule: **every** read/write of a tenant-owned aggregate requires the principal's user id,
  enforced at the repository layer and asserted by cross-tenant tests.

## Module responsibilities

- identity: OIDC flow, user provisioning, session issue/validate/revoke.
- connections: connection CRUD, validation & discovery use cases (calls catalog + credentials).
- credentials: envelope encrypt/decrypt, gateway token generation/verification (called by identity? no — gateway authn lives in gateway; verification helper lives in credentials).
- gateway: /mcp transport + JSON-RPC + upstream routing (consumes connections, credentials, catalog, audit).
- catalog: snapshot persistence and queries.
- audit: append + scoped query.
