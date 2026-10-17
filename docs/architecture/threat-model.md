# Stein-Gate — Threat Model

Scope: MVP architecture (single-node modular monolith + PostgreSQL + Next.js frontend).
Method: STRIDE-lite per trust boundary. Upstream MCP content is **untrusted data** throughout.

## Assets

- Provider credentials (Notion/GitHub tokens) — highest value.
- Gateway tokens (grant MCP access to a user's tools).
- Browser sessions; user PII (email, name, avatar).
- Tool execution capability (a user's upstream permissions).
- Audit trail integrity.

## Boundary 1: MCP client ↔ gateway `/mcp`

| Threat | Scenario | Mitigation | Residual risk |
|---|---|---|---|
| Credential theft (S) | brute-force / enumeration of `sg_` tokens | 256-bit CSPRNG tokens; SHA-256 verifier lookup; rate limit 60/min; generic 401 | negligible |
| Spoofed session (S) | replaying `Mcp-Session-Id` without token | session registry binds sid→user; **every** POST requires bearer auth; sid is 128-bit random; sid alone grants nothing | none |
| Tampering (T) | altered JSON-RPC bodies | TLS termination external; body cap 1 MiB; strict parsing; ids are strings only | standard |
| Resource exhaustion (R) | unbounded sessions/streams | caps: 1024 sessions, TTL 24h cleanup, no GET/SSE stream (405), per-token rate limit, semaphore on upstream calls | DoS by traffic volume (out of scope: edge protection) |
| Info disclosure (I) | error details leaking internals | generic error codes; never echo args/tokens/stacks | — |
| Repudiation (R) | denied tool executions | `gateway.tool_executed` audit events with connection + tool name | — |
| Elevation (E) | one user executing another's tools | namespace → connection → owner check before every call; cross-tenant tests | none (covered by tests) |

## Boundary 2: Browser ↔ management API

| Threat | Scenario | Mitigation |
|---|---|---|
| Session fixation (S) | attacker sets victim's cookie | session issued only server-side at callback; cookie HttpOnly; ids unguessable |
| OAuth callback attack (S) | code interception / mix-up | state (single-use, 10-min TTL, server-stored) + PKCE S256 + nonce; redirect_uri exact-match allowlist; one configured redirect per deployment |
| CSRF (T) | forged state-changing requests | SameSite=Lax + JSON content-type requirement; no GET mutations; cookie SameSite blocks subresource sends |
| Cross-user access (E) | id guessing / IDOR | owner-scoped queries; foreign ids → 404; Alice/Bob test suite |
| Info disclosure (I) | PII leakage | `/api/v1/me` returns only the principal's profile |
| Enumeration (R) | valid/invalid email probing | login always redirects uniformly; no user-enumeration endpoints |

## Boundary 3: Gateway ↔ upstream MCP servers

| Threat | Scenario | Mitigation |
|---|---|---|
| SSRF (S/E) | user registers internal metadata/loopback endpoints | URL scheme enforcement + DNS-filtering resolver (loopback/private/link-local/CGNAT/multicast); 169.254.169.254 blocked; port allowlist 443 (80 dev); private networks off by default |
| DNS rebinding (T) | attacker flips DNS between validation and call | same resolver applies per-connection resolution; residual: TOCTOU across long-lived clients — roadmap: pin resolved IPs for client lifetime |
| Redirect abuse (T) | 302 to internal target | ≤2 redirects, scheme-locked, resolver still applies |
| Credential leak (I) | malicious server echoes headers | secrets only in Authorization header; never logged; response bodies never stored raw in logs |
| Malicious metadata / tool poisoning (E) | tool descriptions inject instructions to LLMs | gateway treats descriptions as data; no gateway-side instruction execution; UI renders them as text (no HTML injection); audit names only |
| Response abuse (I) | huge/never-ending responses | 30s call timeout, response stream cap 8 MiB, upstream concurrency semaphore |
| Token replay upstream (S) | stolen Notion token used elsewhere | out of gateway control; rotation/revocation flows documented for provider tokens |

## Boundary 4: App ↔ PostgreSQL

| Threat | Scenario | Mitigation |
|---|---|---|
| SQL injection (T/E) | — | parameterized SQLx everywhere; no string-built SQL |
| Credential theft at rest (I) | DB dump | only AES-256-GCM ciphertexts live in DB; key external |
| Token theft at rest (I) | DB dump | only SHA-256 verifiers of sessions/gateway tokens |
| Audit tampering (T/R) | — | append-only discipline (no UPDATE/DELETE paths in code); app role without UPDATE on audit_events (roadmap hardening) |

## Boundary 5: Supply chain

- Minimal dependency tree; lockfile-pinned versions; dependency updates reviewed.
- Frontend: no runtime HTML injection (React escaping; tool descriptions rendered as text).

## Explicit non-goals (accepted)

- DDoS/edge protections → external to MVP.
- Provider OAuth lifecycle (authorization code + refresh to Notion etc.) → deferred; BLOCKERS tracks it.
- Full 2026-07-28 native lifecycle downstream.
- Per-request DB RLS enforcement (deferred with ADR-0004).
