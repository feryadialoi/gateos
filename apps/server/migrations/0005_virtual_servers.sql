-- ADR-0007: Virtual MCP Servers. Curated, owner-scoped projections over the
-- user's own upstream connections, exposed through the same /mcp gateway.
-- Every tenant-owned table carries owner_user_id (ADR-0004).

CREATE TABLE virtual_servers (
    id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_user_id       UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    slug                TEXT NOT NULL,
    name                TEXT NOT NULL,
    description         TEXT,
    status              TEXT NOT NULL DEFAULT 'draft'
        CONSTRAINT virtual_servers_status_check CHECK (status IN ('draft', 'active', 'disabled', 'deleting')),
    endpoint_identifier TEXT NOT NULL,
    version             BIGINT NOT NULL DEFAULT 1,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT virtual_servers_owner_slug_key UNIQUE (owner_user_id, slug),
    CONSTRAINT virtual_servers_owner_name_key UNIQUE (owner_user_id, name),
    CONSTRAINT virtual_servers_endpoint_key UNIQUE (endpoint_identifier)
);

CREATE INDEX virtual_servers_owner_idx ON virtual_servers (owner_user_id);

CREATE TABLE virtual_server_mappings (
    id                           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    virtual_server_id            UUID NOT NULL REFERENCES virtual_servers (id) ON DELETE CASCADE,
    -- Denormalized owner guard: keeps every tenant-owned row directly
    -- owner-scoped and cascades with the user, mirroring ADR-0004.
    owner_user_id                UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    connection_id                UUID NOT NULL REFERENCES mcp_connections (id) ON DELETE CASCADE,
    capability_kind              TEXT NOT NULL DEFAULT 'tool'
        CONSTRAINT virtual_server_mappings_kind_check CHECK (capability_kind IN ('tool')),
    upstream_name                TEXT NOT NULL,
    public_name                  TEXT NOT NULL,
    enabled                      BOOLEAN NOT NULL DEFAULT TRUE,
    requires_confirmation        BOOLEAN NOT NULL DEFAULT FALSE,
    timeout_ms                   INTEGER,
    maximum_request_bytes        BIGINT,
    maximum_response_bytes       BIGINT,
    policy_config                JSONB NOT NULL DEFAULT '{}',
    accepted_schema_fingerprint  TEXT,
    last_seen_schema_fingerprint TEXT,
    accepted_input_schema        JSONB,
    stale_reason                 TEXT
        CONSTRAINT virtual_server_mappings_stale_check CHECK (stale_reason IN ('schema_changed', 'upstream_missing')),
    created_at                   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at                   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT virtual_server_mappings_public_name_key UNIQUE (virtual_server_id, public_name)
);

CREATE INDEX virtual_server_mappings_vs_idx ON virtual_server_mappings (virtual_server_id);
CREATE INDEX virtual_server_mappings_connection_idx ON virtual_server_mappings (connection_id);

-- Existing credential schemes gain an optional virtual-server scope.
-- NULL keeps today's semantics exactly: the credential sees all owned
-- connections at /mcp (no migration of existing clients required).
ALTER TABLE gateway_credentials
    ADD COLUMN virtual_server_id UUID REFERENCES virtual_servers (id) ON DELETE CASCADE;

ALTER TABLE mcp_client_grants
    ADD COLUMN virtual_server_id UUID REFERENCES virtual_servers (id) ON DELETE CASCADE;

-- The consent flow carries the optional virtual-server restriction the user
-- chose at approval time; the resulting grant inherits it.
ALTER TABLE mcp_client_auth_flows
    ADD COLUMN virtual_server_id UUID REFERENCES virtual_servers (id) ON DELETE SET NULL;

CREATE INDEX gateway_credentials_virtual_server_idx ON gateway_credentials (virtual_server_id);
CREATE INDEX mcp_client_grants_virtual_server_idx ON mcp_client_grants (virtual_server_id);
