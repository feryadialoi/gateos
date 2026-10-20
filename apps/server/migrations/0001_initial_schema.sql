-- Stein-Gate initial schema.
-- Timestamps are stored in UTC (timestamptz). UUID v4 primary keys.

SET statement_timeout = 0;

-- ==============================
-- Identity
-- ==============================

CREATE TABLE users (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email        TEXT NOT NULL,
    display_name TEXT NOT NULL,
    avatar_url   TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX users_email_key ON users (email);

CREATE TABLE external_identities (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    provider   TEXT NOT NULL,                -- e.g. 'google'
    subject    TEXT NOT NULL,                -- stable external subject identifier
    email      TEXT NOT NULL,
    email_verified BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT external_identities_provider_subject_key UNIQUE (provider, subject)
);

CREATE INDEX external_identities_user_idx ON external_identities (user_id);

CREATE TABLE browser_sessions (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL,                -- SHA-256 hex of the opaque session token
    user_agent TEXT,
    ip_address TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    CONSTRAINT browser_sessions_token_hash_key UNIQUE (token_hash),
    CONSTRAINT browser_sessions_expiry_check CHECK (expires_at > created_at)
);

CREATE INDEX browser_sessions_user_idx ON browser_sessions (user_id);

-- Short-lived OAuth flow state (state, PKCE verifier, nonce) with a random reference id in the cookie.
CREATE TABLE oauth_states (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    state         TEXT NOT NULL,
    pkce_verifier TEXT NOT NULL,
    nonce         TEXT NOT NULL,
    redirect_to   TEXT,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at    TIMESTAMPTZ NOT NULL,
    CONSTRAINT oauth_states_state_key UNIQUE (state),
    CONSTRAINT oauth_states_ttl_check CHECK (expires_at > created_at)
);

-- ==============================
-- MCP connections & credentials
-- ==============================

CREATE TABLE mcp_connections (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_user_id     UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    slug              TEXT NOT NULL,         -- stable, rename-safe namespace key (unique per owner)
    display_name      TEXT NOT NULL,
    description       TEXT,
    server_url        TEXT NOT NULL,
    transport_type    TEXT NOT NULL DEFAULT 'streamable_http'
        CONSTRAINT mcp_connections_transport_check CHECK (transport_type IN ('streamable_http')),
    auth_type         TEXT NOT NULL DEFAULT 'none'
        CONSTRAINT mcp_connections_auth_type_check CHECK (auth_type IN ('none', 'bearer')),
    status            TEXT NOT NULL DEFAULT 'active'
        CONSTRAINT mcp_connections_status_check CHECK (status IN ('active', 'disabled')),
    enabled           BOOLEAN NOT NULL DEFAULT TRUE,
    last_connected_at TIMESTAMPTZ,
    last_test_at      TIMESTAMPTZ,
    last_test_ok      BOOLEAN,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT mcp_connections_owner_slug_key UNIQUE (owner_user_id, slug),
    CONSTRAINT mcp_connections_owner_name_key UNIQUE (owner_user_id, display_name)
);

CREATE INDEX mcp_connections_owner_idx ON mcp_connections (owner_user_id);

-- One credential per connection (only for auth_type = 'bearer'); AES-256-GCM envelope.
CREATE TABLE connection_credentials (
    connection_id UUID PRIMARY KEY REFERENCES mcp_connections (id) ON DELETE CASCADE,
    ciphertext    TEXT NOT NULL,             -- v1:{key_id}:{base64(nonce || ciphertext || tag)}
    key_id        TEXT NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ==============================
-- Gateway credentials (MCP client auth)
-- ==============================

CREATE TABLE gateway_credentials (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_user_id UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    token_prefix TEXT NOT NULL,              -- first 8 chars for display, e.g. sg_ab12cd34
    token_hash   TEXT NOT NULL,              -- SHA-256 hex verifier of the raw token
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ,
    last_used_at TIMESTAMPTZ,
    revoked_at   TIMESTAMPTZ,
    CONSTRAINT gateway_credentials_token_hash_key UNIQUE (token_hash),
    CONSTRAINT gateway_credentials_prefix_check CHECK (token_prefix LIKE 'sg_%')
);

CREATE INDEX gateway_credentials_owner_idx ON gateway_credentials (owner_user_id);

-- ==============================
-- Catalog: capability snapshots
-- ==============================

CREATE TABLE capability_snapshots (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    connection_id UUID NOT NULL REFERENCES mcp_connections (id) ON DELETE CASCADE,
    server_name    TEXT,
    server_version TEXT,
    protocol_version TEXT,
    tools         JSONB NOT NULL DEFAULT '[]'::jsonb,
    resources     JSONB NOT NULL DEFAULT '[]'::jsonb,
    prompts       JSONB NOT NULL DEFAULT '[]'::jsonb,
    captured_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX capability_snapshots_connection_idx
    ON capability_snapshots (connection_id, captured_at DESC);

-- ==============================
-- Audit
-- ==============================

CREATE TABLE audit_events (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id       UUID REFERENCES users (id) ON DELETE SET NULL,
    action        TEXT NOT NULL,
    resource_type TEXT,
    resource_id   UUID,
    detail        JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX audit_events_user_created_idx ON audit_events (user_id, created_at DESC);
