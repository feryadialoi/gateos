# Standalone mode

`gateos standalone` runs GateOS on one computer as one program: the database (SQLite) and the web
UI are inside it, and nobody signs in (ADR-0012). The hosted server keeps PostgreSQL and Google
sign-in. Asked by 兴来大人 on 2026-12-29; the plan was approved the same day.

## Systems

```mermaid
C4Context
  Person(user, "User", "Owner of this computer")
  System_Ext(client, "MCP client", "Claude, Cursor and others, on the same computer")
  System(app, "gateos standalone", "Web UI, management API and /mcp on 127.0.0.1:8180")
  SystemDb(data, "~/.gateos", "gateos.db and encryption.key")
  System_Ext(upstream, "MCP servers", "Local or on the internet")
  Rel(user, app, "manages connections", "HTTP, no sign-in")
  Rel(client, app, "calls tools", "MCP, no token")
  Rel(app, data, "reads and writes", "SQLite")
  Rel(app, upstream, "calls tools", "MCP over HTTP")
```

## Decisions

```mermaid
flowchart TD
  req["Request"] --> host{"Host is 127.0.0.1, localhost or [::1]?"}
  host -->|no| r403["403"]
  host -->|yes| origin{"Origin sent, and not this server?"}
  origin -->|yes| r403
  origin -->|no| mcp{"Path is /mcp and a token is sent?"}
  mcp -->|no| local["Runs as the local user"]
  mcp -->|yes| valid{"Token is live?"}
  valid -->|yes| owner["Runs as the token's owner"]
  valid -->|no| r401["401"]
```

## Requirements

- R-001: In standalone mode the management API answers without a session, as the one local user, and
  `GET /api/v1/me` has `standalone: true`.
  Why: there is nobody else to tell apart.
  - AC-001: Given a standalone server and no cookie or token, when `/api/v1/me` is read, then it
    answers 200 with `standalone: true`; a second start keeps the same user id.
- R-002: The hosted server is unchanged: without a session the API answers 401, and `/api/v1/me`
  has `standalone: false`.
  - AC-002: Given a server that is not standalone, when `/api/v1/me` and `/mcp` are called without a
    token, then both answer 401.
- R-003: The no-login code, SQLite and the embedded UI are compiled only with the Cargo feature
  `standalone`, which is off by default.
  Why: no setting can then open the hosted server.
  - AC-003: Given the default features of `gateos-server`, when its dependency tree is listed, then
    SQLite is not in it.
- R-004: In standalone mode `/mcp` works without a token, as the local user, and such calls have no
  rate limit. A token that is sent must be valid.
  - AC-004: Given a standalone server with a connection, when a client initializes, lists tools and
    calls one with no `Authorization` header, then the tool's result comes back, and more than 60
    calls in a minute are answered.
  - AC-005: Given a standalone server, when `/mcp` is called with an unknown token, then it answers 401.
- R-005: A standalone server answers 403 when `Host` is not a loopback name, or when `Origin` is sent
  and is not a loopback address on its own port.
  Why: without a sign-in, any website the user visits could otherwise reach it.
  - AC-006: Given a standalone server, when a request has `Host: evil.example`, or
    `Origin: https://evil.example`, or `Origin: null`, then it answers 403 on `/mcp` and `/api/v1`.
- R-006: A standalone server listens on 127.0.0.1 only.
  - AC-007: Given the standalone settings, when they are read, then the address to listen on is
    127.0.0.1 with the chosen port.
- R-007: All data is in one folder, `~/.gateos` by default, that only its owner can open. The
  encryption key is made on the first start.
  - AC-008: Given an empty folder, when standalone starts, stops and starts again, then connections
    and their saved credentials still work, the folder has mode 0700 and the key file 0600.
  - AC-009: Given a folder with a database but no key file, when standalone starts, then it stops
    with a message that names the missing file, and makes no new key.
- R-008: Every query gives the same result on PostgreSQL and SQLite.
  - AC-010: Given SQLite, when more activity events than one page are read page by page, then every
    event comes once, newest first.
- R-009: The binary serves the web UI on the same address, also when a connection page is opened
  directly or reloaded.
  - AC-011: Given a standalone server, when `/`, `/dashboard`, `/connections/<id>` and an unknown path
    are opened, then they answer a redirect to `/dashboard`, 200, 200 and 404.
- R-010: The web UI in standalone mode has no Sign out and no Sessions, and the Gateway page gives a
  client configuration with only the URL.
  - AC-012: Given `standalone: true`, when the account menu, Settings and Gateway are opened, then
    neither Sign out nor Sessions is there, and the configuration has no `Authorization`.
- R-011: `gateos tui` without `--server` uses the standalone server on this computer when one runs,
  and needs no sign-in for it.
  - AC-013: Given a server whose `/api/v1/me` answers without a token and says `standalone: true`,
    when the CLI looks for it, then it is used without a token; a server that answers 401 is not.

## Assumptions

- Any program on the computer, and any other account on it, can use the connected tools. That is the
  price of having no sign-in, and the README says so.
- Moving data from a PostgreSQL install is not part of this.
