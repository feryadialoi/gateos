-- CLI (TUI) loopback login: single-use authorization codes bound to a PKCE
-- challenge. A signed-in browser approves the request, the code travels to the
-- TUI's 127.0.0.1 listener, and the TUI exchanges it (with the verifier) for an
-- ordinary browser_sessions row. Only the code hash is stored.
CREATE TABLE cli_login_codes (
    code_hash      TEXT PRIMARY KEY,
    user_id        UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    code_challenge TEXT NOT NULL,
    expires_at     TIMESTAMPTZ NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX cli_login_codes_expires_at_idx ON cli_login_codes (expires_at);
