-- Downstream OAuth 2.1 authorization server storage: coding agents and other
-- MCP clients authenticate to /mcp via browser-consented grants (SSO-tied).

CREATE TABLE mcp_client_registrations (
    id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    client_id_hash TEXT NOT NULL,          -- SHA-256 of the opaque client_id
    client_name    TEXT NOT NULL,
    redirect_uris  JSONB NOT NULL,         -- exact-match list (loopback allowed)
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at   TIMESTAMPTZ,
    revoked_at     TIMESTAMPTZ,
    CONSTRAINT mcp_client_registrations_client_id_hash_key UNIQUE (client_id_hash)
);

CREATE TABLE mcp_client_grants (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id           UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    client_id_hash    TEXT NOT NULL,
    client_name       TEXT NOT NULL,
    access_token_hash TEXT NOT NULL,
    refresh_token_hash TEXT,
    scopes            TEXT NOT NULL DEFAULT 'mcp',
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at        TIMESTAMPTZ NOT NULL,
    last_used_at      TIMESTAMPTZ,
    revoked_at        TIMESTAMPTZ,
    CONSTRAINT mcp_client_grants_access_token_hash_key UNIQUE (access_token_hash),
    CONSTRAINT mcp_client_grants_refresh_hash_key UNIQUE (refresh_token_hash)
);

CREATE INDEX mcp_client_grants_user_idx ON mcp_client_grants (user_id, created_at DESC);

-- Outstanding authorization requests (browser consent → token exchange).
CREATE TABLE mcp_client_auth_flows (
    id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    client_id_text TEXT NOT NULL,           -- raw client_id during the flow only
    redirect_uri   TEXT NOT NULL,
    run_state      TEXT NOT NULL,           -- provider state echoed back to agent
    code_challenge TEXT NOT NULL,
    scopes         TEXT NOT NULL DEFAULT 'mcp',
    user_id        UUID REFERENCES users (id) ON DELETE CASCADE,
    code_hash      TEXT,
    code_expires_at TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at     TIMESTAMPTZ NOT NULL,
    CONSTRAINT mcp_client_auth_flows_run_state_key UNIQUE (run_state),
    CONSTRAINT mcp_client_auth_flows_ttl_check CHECK (expires_at > created_at)
);

CREATE INDEX mcp_client_auth_flows_code_idx ON mcp_client_auth_flows (code_hash);
