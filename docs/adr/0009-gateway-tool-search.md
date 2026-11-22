# ADR-0009: Gateway Tool Search: Meta Tools Instead of the Full Catalog

## Status
Accepted

## Context
`tools/list` on `/mcp` returns every tool of every enabled connection, each with
its full `inputSchema`. With a few large upstreams (GitHub alone exposes about 50
tools) the list fills a large part of the agent's context window before any work
starts, and every tool description competes for the model's attention. Some
clients defer MCP tools on their own; most (opencode, Cursor) do not.

## Alternatives
1. **Search + call proxy meta tools (chosen).** `tools/list` returns two tools;
   the agent searches, then calls through a proxy. Works with every MCP client.
2. **Search + `notifications/tools/list_changed`.** Each search adds the matches
   to the session's tool list and notifies the client. Needs server push on the
   GET stream (today keepalive only) and client support for `list_changed`,
   which is uneven. Deferred.
3. **Search that returns names the client calls directly.** Clients reject a
   tool name that was not in `tools/list`, so this fails on Claude Code, Cursor
   and opencode.

## Decision
- Per-user setting `users.tool_exposure`: `full` (default, unchanged behavior)
  or `search`. Read and written through `GET/PUT /api/v1/me/gateway-settings`,
  toggled on the web `/gateway` page and in the TUI Gateway tab (`m`).
- In `search` mode `tools/list` returns exactly:
  - `gateos__search_tools {query, limit?}`: ranks the caller's catalog and
    returns the matches with their full `inputSchema` (default 5, max 20).
    `select:a,b` returns exact names. The description names the caller's
    enabled connections so the agent knows what is searchable.
  - `gateos__call_tool {name, arguments}`: unwraps the call and runs the
    ordinary `tools/call` path, so ownership resolution, audit, metrics and
    spans are identical to a direct call. Wrapping a meta tool is refused.
- Both meta tools are handled in either mode, so a client holding a stale list
  keeps working after the setting changes. Direct `tools/call` with a real tool
  name also keeps working in `search` mode.
- Ranking is lexical and in process: name tokens weigh most, then title,
  connection name and description, plus a bonus when the whole query appears in
  the name. No embeddings and no Jev, which would need the user's provider key
  and add latency to every search.
- The catalog for search is cached per user for 60 s (in memory, at most 1024
  users), because building it runs live discovery against every connection.
- The connection slug `gateos` is reserved: a connection named "GateOS" gets a
  random suffix, so no user tool can shadow `gateos__*`.

## Consequences
- Agents in `search` mode spend one extra round trip per new tool.
- A connection added or changed shows up in search after at most 60 s.
- Clients cache `tools/list`; after changing the setting they must reconnect to
  see the new list. The UI says so.
- Existing connections that already have the slug `gateos` keep it. In that
  case the meta tools take precedence over its tools of the same name.

## Validation
- Unit tests in `modules/gateway/toolsearch.rs`: ranking order, connection-name
  matching, no-match, limit vs total, `select:` order.
- `tests/gateway_protocol.rs::search_mode_exposes_meta_tools_and_proxies_calls`:
  settings API (default, update, 401), reserved slug, `tools/list` returns only
  the two meta tools, search stays inside the caller's catalog, `call_tool`
  executes, a foreign tool is rejected through the proxy, meta-in-meta is
  refused, direct calls still work, and switching back to `full` restores the
  full list.
