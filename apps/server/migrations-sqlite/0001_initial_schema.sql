-- The schema of `migrations/` up to 0008, for SQLite (ADR-0012).
--
-- Ids are UUID v4 as 16 bytes. Times are UTC text of one fixed width, the form
-- `platform::db` writes, so comparing them as text is right. JSON is text.
-- A later change to `migrations/` needs a file here too.

CREATE TABLE users (
    id            BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    email         TEXT NOT NULL UNIQUE,
    display_name  TEXT NOT NULL,
    avatar_url    TEXT,
    tool_exposure TEXT NOT NULL DEFAULT 'full' CHECK (tool_exposure IN ('full', 'search', 'code')),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))
) STRICT;

CREATE TABLE external_identities (
    id             BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    user_id        BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    provider       TEXT NOT NULL,
    subject        TEXT NOT NULL,
    email          TEXT NOT NULL,
    email_verified INTEGER NOT NULL DEFAULT FALSE,
    created_at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    UNIQUE (provider, subject)
) STRICT;

CREATE INDEX external_identities_user_idx ON external_identities (user_id);

CREATE TABLE browser_sessions (
    id         BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    user_id    BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    user_agent TEXT,
    ip_address TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    expires_at TEXT NOT NULL,
    revoked_at TEXT,
    CHECK (expires_at > created_at)
) STRICT;

CREATE INDEX browser_sessions_user_idx ON browser_sessions (user_id);

CREATE TABLE oauth_states (
    id            BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    state         TEXT NOT NULL UNIQUE,
    pkce_verifier TEXT NOT NULL,
    nonce         TEXT NOT NULL,
    redirect_to   TEXT,
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    expires_at    TEXT NOT NULL,
    CHECK (expires_at > created_at)
) STRICT;

CREATE TABLE cli_login_codes (
    code_hash      TEXT PRIMARY KEY,
    user_id        BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    code_challenge TEXT NOT NULL,
    expires_at     TEXT NOT NULL,
    created_at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))
) STRICT;

CREATE INDEX cli_login_codes_expires_at_idx ON cli_login_codes (expires_at);

CREATE TABLE mcp_connections (
    id                BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    owner_user_id     BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    slug              TEXT NOT NULL,
    display_name      TEXT NOT NULL,
    description       TEXT,
    server_url        TEXT NOT NULL,
    transport_type    TEXT NOT NULL DEFAULT 'streamable_http'
        CHECK (transport_type IN ('streamable_http', 'builtin')),
    auth_type         TEXT NOT NULL DEFAULT 'none' CHECK (auth_type IN ('none', 'bearer', 'oauth')),
    status            TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disabled')),
    enabled           INTEGER NOT NULL DEFAULT TRUE,
    last_connected_at TEXT,
    last_test_at      TEXT,
    last_test_ok      INTEGER,
    created_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    UNIQUE (owner_user_id, slug),
    UNIQUE (owner_user_id, display_name)
) STRICT;

CREATE TABLE connection_credentials (
    connection_id BLOB PRIMARY KEY REFERENCES mcp_connections (id) ON DELETE CASCADE,
    ciphertext    TEXT NOT NULL,
    key_id        TEXT NOT NULL,
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))
) STRICT;

CREATE TABLE provider_oauth_flows (
    id                     BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    user_id                BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    connection_id          BLOB NOT NULL REFERENCES mcp_connections (id) ON DELETE CASCADE,
    state_hash             TEXT NOT NULL UNIQUE,
    code_verifier          TEXT NOT NULL,
    client_id              TEXT NOT NULL,
    client_secret_envelope TEXT,
    redirect_uri           TEXT NOT NULL,
    authorization_endpoint TEXT NOT NULL,
    token_endpoint         TEXT NOT NULL,
    scope                  TEXT,
    created_at             TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    expires_at             TEXT NOT NULL,
    CHECK (expires_at > created_at)
) STRICT;

CREATE INDEX provider_oauth_flows_connection_idx ON provider_oauth_flows (connection_id);

CREATE TABLE gateway_credentials (
    id            BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    owner_user_id BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    token_prefix  TEXT NOT NULL CHECK (token_prefix LIKE 'go_%'),
    token_hash    TEXT NOT NULL UNIQUE,
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    expires_at    TEXT,
    last_used_at  TEXT,
    revoked_at    TEXT
) STRICT;

CREATE INDEX gateway_credentials_owner_idx ON gateway_credentials (owner_user_id);

CREATE TABLE mcp_client_registrations (
    id             BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    client_id_hash TEXT NOT NULL UNIQUE,
    client_name    TEXT NOT NULL,
    redirect_uris  TEXT NOT NULL,
    created_at     TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    last_used_at   TEXT,
    revoked_at     TEXT
) STRICT;

CREATE TABLE mcp_client_grants (
    id                 BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    user_id            BLOB NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    client_id_hash     TEXT NOT NULL,
    client_name        TEXT NOT NULL,
    access_token_hash  TEXT NOT NULL UNIQUE,
    refresh_token_hash TEXT UNIQUE,
    scopes             TEXT NOT NULL DEFAULT 'mcp',
    created_at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    expires_at         TEXT NOT NULL,
    last_used_at       TEXT,
    revoked_at         TEXT
) STRICT;

CREATE INDEX mcp_client_grants_user_idx ON mcp_client_grants (user_id, created_at DESC);

CREATE TABLE mcp_client_auth_flows (
    id              BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    client_id_text  TEXT NOT NULL,
    redirect_uri    TEXT NOT NULL,
    run_state       TEXT NOT NULL,
    code_challenge  TEXT NOT NULL,
    scopes          TEXT NOT NULL DEFAULT 'mcp',
    user_id         BLOB REFERENCES users (id) ON DELETE CASCADE,
    code_hash       TEXT,
    code_expires_at TEXT,
    created_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    expires_at      TEXT NOT NULL,
    CHECK (expires_at > created_at)
) STRICT;

CREATE INDEX mcp_client_auth_flows_code_idx ON mcp_client_auth_flows (code_hash);
CREATE INDEX mcp_client_auth_flows_expires_idx ON mcp_client_auth_flows (expires_at);

CREATE TABLE capability_snapshots (
    id               BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    connection_id    BLOB NOT NULL REFERENCES mcp_connections (id) ON DELETE CASCADE,
    server_name      TEXT,
    server_version   TEXT,
    protocol_version TEXT,
    tools            TEXT NOT NULL DEFAULT '[]',
    resources        TEXT NOT NULL DEFAULT '[]',
    prompts          TEXT NOT NULL DEFAULT '[]',
    captured_at      TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))
) STRICT;

CREATE INDEX capability_snapshots_connection_idx
    ON capability_snapshots (connection_id, captured_at DESC);

CREATE TABLE audit_events (
    id            BLOB PRIMARY KEY DEFAULT (unhex(hex(randomblob(6)) || '4' || substr(hex(randomblob(2)), 2) || substr('89AB', 1 + (random() & 3), 1) || substr(hex(randomblob(8)), 2))),
    user_id       BLOB REFERENCES users (id) ON DELETE SET NULL,
    action        TEXT NOT NULL,
    resource_type TEXT,
    resource_id   BLOB,
    detail        TEXT NOT NULL DEFAULT '{}',
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))
) STRICT;

CREATE INDEX audit_events_user_created_idx ON audit_events (user_id, created_at DESC);
