# ADR-0008: Terminal UI Login: Browser Loopback with PKCE, Bearer Session Tokens

## Status
Accepted

## Context
GateOS gains a command-line client, `gateos` (`apps/cli`), whose terminal UI manages connections, tools, gateway
credentials and activity through the existing management API. That API only
accepted the `go_session` HttpOnly cookie, which only a browser can obtain through
Google OIDC (ADR-0002). A terminal process needs its own way to get a session.

## Alternatives
1. **Browser loopback login (chosen).** The TUI listens on `127.0.0.1:<port>`,
   opens the browser to a GateOS page, the signed-in user approves, and a one-time
   code comes back to the listener. The same flow as `gh auth login` / `gcloud`.
2. **Personal access tokens.** Created in the web UI and pasted into the TUI.
   Adds a third credential kind with its own table, expiry and revocation UI.
3. **Reuse gateway credentials (`go_...`) on the management API.** Rejected:
   ADR-0002 keeps gateway and management access separate on purpose.

## Decision
- `GET /auth/cli/authorize?port&code_challenge&state`: signed out, redirect
  through `/auth/google/login?next=...`; signed in, render a confirmation page.
- `POST /auth/cli/authorize` (form): issues a single-use code (256-bit, stored as
  SHA-256 hash in `cli_login_codes`, 120 s TTL) bound to the PKCE S256 challenge,
  then 303 to `http://127.0.0.1:{port}/callback?code&state`. The host is fixed to
  loopback; the caller only chooses a port >= 1024.
- `POST /auth/cli/token {code, code_verifier}`: consumes the code, checks
  `S256(verifier) == challenge`, creates an ordinary `browser_sessions` row and
  returns the raw token once (`Cache-Control: no-store`). Rate limited per IP.
- The `AuthUser` extractor accepts the session token from the cookie or from
  `Authorization: Bearer`. Both resolve against `browser_sessions` only, so a
  gateway credential never authenticates the management API.
- The TUI stores the token in the OS keychain (service `gateos`, account =
  server origin).

## Security notes
- CSRF on approval: the session cookie is `SameSite=Lax`, so a cross-site form
  POST arrives without it and is rejected with 401.
- Code interception: a code alone is useless without the verifier, which never
  leaves the TUI process.
- Login CSRF (someone else's code delivered to your TUI): the TUI checks `state`.
- The confirmation page escapes the email; `port`, `code_challenge` and `state`
  are validated to safe character sets before being echoed.
- Residual risk: local malware able to bind loopback ports or read the keychain
  is out of scope, as it is for every CLI that uses this pattern.

## Consequences
- TUI sessions appear as regular sessions: `POST /auth/logout` with the Bearer
  token revokes one, and "sign out everywhere" revokes them all.
- Session lifetime equals `GATEOS_SESSION_TTL_SECS`. After expiry the TUI reports
  the expired session and `gateos login` signs in again.

## Validation
- `apps/server/tests/cli_login.rs`: full flow (signed-out redirect, confirmation
  page, approve, exchange, Bearer `/api/v1/me`, single use, Bearer logout) and
  rejections (wrong verifier consumes the code, unknown code, approval without
  cookie, malformed parameters, gateway credential as Bearer).
