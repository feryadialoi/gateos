# ADR-0002: Authentication — Google OIDC + Server-Side Sessions, Separate Gateway Credentials

## Status
Accepted

## Context
Browser users sign in with Google SSO. Separately, MCP clients (Claude, Cursor, custom agents) authenticate to the gateway endpoint. Browser sessions, MCP protocol sessions, and gateway credentials are distinct concepts with independent lifecycles (PLAN §4).

## Requirements
- Full OIDC validation: issuer, audience, expiration, ID-token signature; state + PKCE for the authorization flow.
- Secure session cookies (HttpOnly, Secure, SameSite=Lax); server-side session records supporting expiration and revocation.
- Gateway credentials: cryptographically generated tokens shown once, stored as one-way verifiers, revocable, expirable.
- Identity keyed by stable Google subject (`sub`), never by email alone.

## Alternatives
1. **JWT-only sessions (stateless)** — revocation requires token versioning/denylist complexity.
2. **Opaque server-side sessions (chosen)** — lookup by token hash; trivial revocation and expiry.
3. **Shared credential for browser and MCP clients** — rejected: couples lifecycles, widens blast radius.

## Evidence
- Jev (2026-10-17): session-cookie + separate hashed gateway tokens rated 0.86 agreement.
- Google OIDC is the standard SSO mechanism for consumer Google accounts; the `openidconnect` crate (v4) performs discovery, JWKS retrieval, and full ID-token validation with reqwest.
- Opaque session tokens hashed with SHA-256 are the established pattern (GitHub PATs, Stripe API keys): the raw token has ≥256 bits of entropy from a CSPRNG, so a fast hash is acceptable — Argon2/bcrypt are for low-entropy passwords and are unnecessary here.

## Trade-offs
- Server-side sessions require a DB lookup per request (acceptable at MVP scale; index on token hash).
- Gateway tokens shown only once at creation — standard trade-off for zero plaintext storage.

## Decision
- Browser: Google OIDC authorization code flow with state + PKCE + nonce; ID token fully validated; user + `external_identities(provider='google', subject)` upserted; opaque 256-bit session token in an HttpOnly cookie, SHA-256 hash stored in `browser_sessions` with `expires_at` and `revoked_at`.
- Gateway: per-user credentials `sg_<43 base64url chars>` (256-bit entropy), stored as SHA-256 hex hash + display prefix; revocation and optional expiry.
- Cookie names: `sg_session` (browser), `sg_oauth` (flow state reference).

## Consequences
- Logout = delete/flag session row + clear cookie. "Sign out everywhere" deletes all of a user's sessions.
- OAuth flow state (state, PKCE verifier, nonce) is persisted server-side in `oauth_states` with short TTL; the cookie carries only a random reference id.
- Gateway authentication is independent of the identity module: `/mcp` resolves `owner_user_id` from the credential verifier, never from cookies.

## Validation
- Integration tests: full callback flow against a stubbed OIDC provider (token endpoint + JWKS), session expiry, logout, cross-user isolation.
- Unit tests: token generation entropy/format, hash verification, expiry logic.
