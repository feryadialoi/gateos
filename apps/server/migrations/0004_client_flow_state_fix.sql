-- The agent-controlled `state` echo value is not a uniqueness key for our
-- flows (agents routinely reuse state across attempts). Flows are keyed by id.
ALTER TABLE mcp_client_auth_flows
    DROP CONSTRAINT mcp_client_auth_flows_run_state_key;

CREATE INDEX mcp_client_auth_flows_expires_idx ON mcp_client_auth_flows (expires_at);
