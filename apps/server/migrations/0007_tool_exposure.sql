-- Per-user gateway tool exposure (ADR-0009).
--   full   : tools/list returns every tool of every enabled connection.
--   search : tools/list returns only gateos__search_tools and gateos__call_tool.
ALTER TABLE users
    ADD COLUMN tool_exposure TEXT NOT NULL DEFAULT 'full'
        CHECK (tool_exposure IN ('full', 'search'));
