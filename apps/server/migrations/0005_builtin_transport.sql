-- Builtin transport: tools served by the gateway binary itself instead of an
-- external streamable-HTTP MCP upstream. A connection with transport_type
-- 'builtin' points at a builtin server via the `builtin://<name>` scheme
-- (currently only builtin://jev — the per-user TypeSafe Jev classification
-- tools). The server_url is never dialed; the gateway implements the tools.
ALTER TABLE mcp_connections
    DROP CONSTRAINT mcp_connections_transport_check;

ALTER TABLE mcp_connections
    ADD CONSTRAINT mcp_connections_transport_check
    CHECK (transport_type IN ('streamable_http', 'builtin'));
