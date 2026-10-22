# GateOS — Security Model

## Principles

- Secure by default; deny unless explicitly allowed.
- Defense in depth (policy ≥ layering: handler checks + scoped queries [+ RLS later]).
- Least privilege per token; independent lifecycles per credential type.
- Secrets never in plaintext at rest, never in logs/errors/telemetry.

## Cryptographic choices

| Concern | Choice |
|---|---|
| Provider credential encryption | AES-256-GCM, 96-bit random nonce per encryption, envelope `v1:{key_id}:{base64(nonce‖ct‖tag)}` |
| Master key | 32 bytes from CSPRNG, base64 in env `GATEOS_ENCRYPTION_KEY`; `key_id` for rotation; never in DB. (Roadmap: KMS envelope.) |
| Session tokens | 32 CSPRNG bytes; cookie `go_session`; store SHA-256 hex |
| Gateway tokens | `go_` + 32 CSPRNG bytes base64url; store SHA-256 hex + 8-char prefix |
| OAuth flow | state + nonce stored server-side (hashed at rest? — state is single-use, short-TTL, random; stored raw is acceptable; cookie carries random reference) + PKCE S256 |
| TLS | HTTP behind reverse proxy/dev only; production terminates TLS externally (compose is local-only for MVP) |

## Authentication & authorization

- Browser: Google OIDC code flow; full ID-token validation (issuer, aud, exp, iat, nonce, JWKS);
  user provisioned on external identity (`provider='google'`, `subject`).
- Every management request resolves the session from `go_session`; `Secure; HttpOnly; SameSite=Lax; Path=/`.
- CSRF: cross-site state-changing requests are mitigated by SameSite=Lax + JSON-only bodies with
  `Content-Type: application/json` requirement (simple `<form>` posts cannot set JSON content-type).
  Documented residual: long-lived Lax cookie top-level navigations; acceptable for MVP API surface (no GET mutations).
- Gateway: `Authorization: Bearer go_…` → SHA-256 lookup → user + revocation/expiry checks.
- Gateway credentials and SSO grants carry an optional `virtual_server_id` scope (ADR-0007).
  `NULL` preserves the legacy all-connections view; `Some` authorizes exactly one active
  virtual server. Scope is immutable for the credential (refresh rotations copy it) and is
  re-read from PostgreSQL on every request; no authorization cache exists.
- Authorization: owner scoping on every query; writes validate ownership before mutation; audit on success.
  Virtual-server routing adds: credential scope → active server → enabled non-stale mapping →
  owned/enabled connection, each step checked server-side.

## Trust boundaries

1. Internet ↔ gateway (MCP clients): bearer auth, rate limit, body cap, Origin check.
2. Browser ↔ management API: session cookie, CSRF posture above, CORS restricted to the web origin.
3. Gateway ↔ upstream MCP servers: SSRF policy; credentials injected only into Authorization headers; upstream output treated as data.
4. DB ↔ app: least-privilege app role; no secrets in DB besides ciphertexts.

## Request protection

| Control | Value |
|---|---|
| Body limit | 1 MiB `/mcp`; 256 KiB management API |
| Timeouts | upstream connect 10s, upstream call 30s, management 20s; graceful shutdown 30s |
| Rate limit | `/mcp`: 60 req/min per token (in-memory token bucket); login/callback: 10/min per IP |
| Concurrency | ≤16 concurrent upstream calls per connection; ≤64 server-wide |
| Input validation | strict serde typing; URL parsing; enum-typed fields; JSON-RPC size/depth cap |
| Errors | RFC-style `{error:{code,message}}`; never include secrets, tokens, or upstream stack traces |

## SSRF policy

Targets must be `https` (http allowed only when `GATEOS_ALLOW_PRIVATE_NETWORKS=true` for dev).

Blocked (resolved at connect time via a filtering DNS resolver): loopback (127.0.0.0/8, ::1),
private (10/8, 172.16/12, 192.168/16), link-local incl. cloud metadata (169.254/16 incl. 169.254.169.254,
fe80::/10), CGNAT (100.64/10), ULA (fc00::/7), 0.0.0.0/8, multicast, and non-80/443 ports are restricted
to 80/443 by default. The resolver applies on every hostname resolution including redirects
(redirects limited to 2, same-scheme). Known residual: pure-DNS rebinding during the validation
window is mitigated by using the same pinned resolution for the actual connection; see threat-model.

## Data protection

- `connection_credentials.ciphertext`: AES-256-GCM envelope; `key_id` supports rotation (re-encrypt on read/write roadmap command).
- Logs/audit contain ids, names, tool names, statuses — never tokens, ciphertexts, args, or Authorization headers.
- Gateways errors map to generic codes (`invalid_token`, `not_found`, `upstream_error`) — 404 (not 403) for foreign ids to avoid resource enumeration.

## Observability exemptions

Metrics labels: route template, status class, tool namespace slug (bounded, user-controlled slugs are
validated `[a-z0-9-]`), outcome. Never user ids, connection ids, or tool arguments (PLAN §15 metrics rule).

## Operator custody of provider credentials (trust model)

Provider credentials (bearer secrets, OAuth token documents, and the TypeSafe API
key behind `builtin://jev`) live in `connection_credentials`, encrypted at rest,
write-only over the API. The operator of the gateway remains inside the trust
boundary by design: the server process must hold the decryption master key in
memory and decrypt a credential at call time, because tool calls execute
server-side whenever an agent invokes the gateway — the user's browser is not
online then. Per-session client-side unlocks or client-held keys are therefore
not representable in this architecture; they would break every async tool call.

Residual trust expectations and mitigations, in order of effectiveness:

1. **Least privilege.** Users should mint a dedicated, revocable, spend-bounded
   provider credential for the gateway instead of reusing a primary key (e.g. a
   separate TypeSafe key for the jev connection, a fine-grained PAT for GitHub).
2. **Transparency.** Every tool execution is recorded in the audit trail
   (`gateway.tool_executed`) with bounded fields; credentials are never returned
   by any API, written to logs, or included in telemetry labels.
3. **Self-hosting / auditability.** The code is open source; deployments that do
   not trust an operator run a single-tenant instance holding their own master
   key (roadmap: KMS envelope encryption, `key_id` rotation — see above).
