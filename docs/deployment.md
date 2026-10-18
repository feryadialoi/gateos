# Stein-Gate — Deployment Guide

How to deploy the complete platform (server + web + PostgreSQL) with Docker Compose,
and what must be configured externally: TLS, Google OAuth origins, encryption keys.

## 0. What you need before starting

| item | where it comes from |
|---|---|
| A domain (e.g. `mcp.example.com`) + TLS termination (reverse proxy) | your infra |
| Google OAuth client (Web application type) | Google Cloud Console |
| Authorized JavaScript origin | `https://your-web-domain` |
| Authorized redirect URI | `https://your-web-domain/auth/google/callback` |
| Encryption key (external secret) | `openssl rand -base64 32` |

Google never talks to the backend directly; the browser completes the OIDC dance
through the web app, whose `/auth/*` paths proxy to the server — hence the redirect
URI points at the **web domain**.

## 1. Environment

Create production `.env` next to `docker-compose.yml` (never commit it):

```bash
# Database
POSTGRES_USER=stein_gate
POSTGRES_PASSWORD=<generated database password>
POSTGRES_DB=stein_gate

# Backend
STEIN_GATE_BROWSER_BASE_URL=https://your-web-domain
STEIN_GATE_PUBLIC_MCP_BASE_URL=https://your-mcp-domain        # where agents reach /mcp
STEIN_GATE_GOOGLE_CLIENT_ID=<client id>
STEIN_GATE_GOOGLE_CLIENT_SECRET=<client secret>
STEIN_GATE_ENCRYPTION_KEY=<the 32-byte base64 key>
STEIN_GATE_ENCRYPTION_KEY_ID=k1
STEIN_GATE_ALLOWED_ORIGINS=https://your-web-domain            # /mcp Origin allowlist
STEIN_GATE_ALLOW_PRIVATE_NETWORKS=false                       # SSRF: private targets OFF
STEIN_GATE_LOG_LEVEL=info
STEIN_GATE_LOG_FORMAT=json
```

Validation in production mode: missing Google credentials or the encryption key fail
startup loudly (`STEIN_GATE_ENVIRONMENT=production`).

## 2. Build and start

```bash
docker compose --profile deploy up -d --build
```

- `postgres` — mapped to host 15432 only for local dev; in production omit the host port
  mapping (internal `postgres:5432` only).
- `server` — Rust Axum binary; migrations run at boot; healthchecks on `/healthz`.
- `web` — Next.js standalone server; proxies `/api/v1` + `/auth/*` to the server.

## 3. Reverse proxy / TLS (not in compose)

Terminate TLS in front of the two HTTP services:

| path/service | target | notes |
|---|---|---|
| `https://your-web-domain/*` | web:3000 | browser + OAuth SSO + API proxy |
| `https://your-mcp-domain/mcp` | server:8080 | MCP clients (coding agents) |
| `https://your-mcp-domain/.well-known/*` | server:8080 | OAuth discovery |
| `https://your-mcp-domain/oauth/*` | server:8080 | token+registration endpoints |
| (everything else on MCP domain) | — | TLS only; the MCP surface is intentionally small |

Add `X-Forwarded-For` forwarding; the auth rate limiter keys on client IP.

## 4. Verify a fresh deployment

```bash
curl -fsS https://your-mcp-domain/healthz                      # → ok
curl -fsS https://your-mcp-domain/readyz                       # → 200
curl -s https://your-mcp-domain/.well-known/oauth-protected-resource/mcp
# → {"resource":"https://your-mcp-domain/mcp","authorization_servers":["https://your-mcp-domain"],...}
```

Then in the browser: `https://your-web-domain/login` → Google sign-in → dashboard.

## 5. Point MCP clients at it

Simplest: give agents the URL — OAuth discovery does the rest:

```bash
claude mcp add --transport http stein-gate https://your-mcp-domain/mcp
```

The agent opens the consent page; the user approves with their Stein-Gate account.
Agents without OAuth support use static gateway credentials from `/gateway`.

## 6. Operations notes

- **Migrations**: embedded and applied at startup; rolling restarts are safe (SQLx tracks the applied set in `_sqlx_migrations`).
- **Backups**: standard PostgreSQL dump; the DB holds only ciphertexts + SHA-256 verifiers — key loss means re-authorizing provider connections and re-issuing client credentials.
- **Key rotation**: `STEIN_GATE_ENCRYPTION_KEY="<newkey>,rotId=<oldkey>"` — first entry encrypts, tagged entries stay available for decryption; envelopes carry their key id.
  (Active key id comes from `STEIN_GATE_ENCRYPTION_KEY_ID` for untagged entries.)
- **Scaling**: modular monolith is single-binary; horizontal scaling would require moving the MCP session registry off process memory (documented in BLOCKERS) and shared rate-limit storage.
- **Secrets hygiene**: never set `STEIN_GATE_ALLOW_PRIVATE_NETWORKS=true` in production; secrets stay out of logs by construction (see security-model.md); rotate the OAuth client secret in Google and the env simultaneously.
