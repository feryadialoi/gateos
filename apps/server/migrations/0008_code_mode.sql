-- Gateway code mode (ADR-0010).
--   code : tools/list returns only gateos__search_tools and gateos__run_code.
ALTER TABLE users DROP CONSTRAINT IF EXISTS users_tool_exposure_check;
ALTER TABLE users
    ADD CONSTRAINT users_tool_exposure_check
        CHECK (tool_exposure IN ('full', 'search', 'code'));
