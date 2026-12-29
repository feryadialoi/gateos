# ADR-0012: Standalone Mode: One Binary Without Sign-in

## Status
Accepted

## Context
Running GateOS for yourself needs PostgreSQL in Docker, the Rust server, the
Next.js server, a Google OAuth client, an `.env` with an encryption key, and a
`go_` token in every MCP client. All of that serves many users on a shared
server. One person on one computer needs none of it.

## Alternatives
1. **One binary: SQLite, web UI and server inside (chosen).** Nothing to install
   or start besides `gateos standalone`. The storage layer must run on two
   databases, and the web app needs a second build target.
2. **Skip the sign-in, keep the stack.** A small change, but Docker, Node and
   three processes remain.
3. **Let the server download and run its own PostgreSQL.** No second SQL dialect,
   but a large download at first start, a second process to supervise, and Node
   is still needed for the UI.

## Decision
- Cargo feature `standalone` on `gateos-server`, off by default and enabled by
  `gateos-cli`. The hosted image does not contain the no-login code, so no
  environment variable can switch sign-in off there.
- `AppState.local_user` holds the one user. `AuthUser` and `/mcp` fall back to it.
  Every query stays scoped to an owner (ADR-0004), as on the hosted server.
- `/mcp` accepts calls without a token and does not rate limit them: all local
  clients would share one bucket. A token that is sent must still be valid.
- What replaces the sign-in: the server listens on 127.0.0.1 only, answers only
  loopback `Host` names (DNS rebinding), and refuses a foreign `Origin`
  (requests made by other websites).
- `platform::db` runs each SQL string on either database. PostgreSQL gets it
  unchanged. For SQLite, `now()` becomes a bound value, and times are stored as
  UTC text of one fixed width, so that comparing and sorting them as text is right.
- `migrations-sqlite/` has its own files. A schema change needs one in each folder,
  and the integration tests run on both databases.
- The web app is exported as static files with `GATEOS_WEB_EXPORT=1` and embedded.
  An export has one page per known address, so `/connections/<id>` is served from
  one placeholder page, `/connections/_`, that reads the id from the address.
- Data lives in `~/.gateos` (0700): `gateos.db` and `encryption.key` (0600). A
  database without its key stops the start, because a new key could not read the
  saved credentials.

## Consequences
- Any program or account on the computer can use the connected tools. Whoever
  needs more than that runs the hosted setup.
- The key lies beside the data it protects, so encryption at rest guards only
  copies of the database file, not the folder.
- Private network targets are allowed, because local MCP servers are the point.
- SQL must stay within what both databases understand.
