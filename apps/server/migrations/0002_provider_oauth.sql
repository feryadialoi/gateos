-- Provider OAuth support: connections may hold delegated provider authorization
-- (access/refresh tokens in the encrypted envelope), plus short-lived
-- authorization-code flow state.

ALTER TABLE mcp_connections
    DROP CONSTRAINT mcp_connections_auth_type_check;
ALTER TABLE mcp_connections
    ADD CONSTRAINT mcp_connections_auth_type_check
    CHECK (auth_type IN ('none', 'bearer', 'oauth'));

-- Outstanding authorization-code flows for MCP providers (browser-consented).
CREATE TABLE provider_oauth_flows (
    id                    UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id               UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    connection_id         UUID NOT NULL REFERENCES mcp_connections (id) ON DELETE CASCADE,
    state_hash            TEXT NOT NULL,
    code_verifier         TEXT NOT NULL,
    client_id             TEXT NOT NULL,
    client_secret_envelope TEXT,             -- encrypted when the provider issued one
    redirect_uri          TEXT NOT NULL,
    authorization_endpoint TEXT NOT NULL,
    token_endpoint        TEXT NOT NULL,
    scope                 TEXT,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at            TIMESTAMPTZ NOT NULL,
    CONSTRAINT provider_oauth_flows_state_hash_key UNIQUE (state_hash),
    CONSTRAINT provider_oauth_flows_ttl_check CHECK (expires_at > created_at)
);

CREATE INDEX provider_oauth_flows_connection_idx ON provider_oauth_flows (connection_id);
