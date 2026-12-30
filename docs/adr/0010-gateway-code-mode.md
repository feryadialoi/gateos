# ADR-0010: Gateway Code Mode: the Agent Writes a Script That Calls Tools

## Status
Accepted

## Context
Search mode (ADR-0009) keeps `tools/list` small, but every tool call is still
one model turn: the agent calls a tool, the whole result lands in its context,
and it decides the next call. A task such as "close every issue labelled
`stale` and post a summary to Slack" takes one turn per issue, and each issue
body passes through the model even when only its number is needed.

In code mode the agent writes one short script. The gateway runs it, the
script calls the caller's tools through a typed API, and only what the script
returns or logs goes back to the model.

## Alternatives
1. **Embedded QuickJS through `rquickjs` (chosen).** A small JavaScript engine
   compiled into the server. No network, file system or process access exists
   unless the host adds it, so the only way out of the sandbox is the tool
   call function the gateway provides. Memory limit and interrupt handler are
   part of the API. Adds a C library to the build, but no V8.
2. **`deno_core` (V8).** Full modern JavaScript and TypeScript, fast. V8 is a
   large prebuilt dependency that adds minutes to CI builds and tens of MB to
   the image, and its isolate is heavier per run. More engine than a glue
   script needs.
3. **Boa (`boa_engine` 0.22.0), a JavaScript engine written in Rust.** No C
   in the engine, but it has no interrupt handler and no heap limit, only
   loop, recursion and stack limits. Measured on the same Mac against
   QuickJS: clean release build 31 s vs 12 s, binary 12.8 MB vs 1.6 MB, a
   5 million step loop 306 ms vs 102 ms, and the runaway regex
   `/(a+)+$/.test('a'.repeat(28)+'b')` ran 12.3 s with no way to stop it,
   where QuickJS stopped it at a 1 s limit. Rejected: one program could hold
   a thread or exhaust the server's memory for every user.
4. **A separate sandbox process or container per run (Deno, Firecracker).**
   Strongest isolation, but a new service to deploy and operate, and a cold
   start on every run. Out of proportion for a gateway that runs code with no
   more power than the caller's own tool calls.
5. **No server execution: return TypeScript declarations for the client to
   run.** MCP clients have no common way to run code, so this works nowhere.

## Decision
- `users.tool_exposure` gains a third value, `code`. Same settings API, web
  `/gateway` toggle and TUI `m` key as ADR-0009.
- In `code` mode `tools/list` returns exactly:
  - `gateos__search_tools {query, limit?}`: as in search mode, but the result
    is text with one TypeScript declaration per match
    (`tools.github.create_issue(args: {...}): Promise<unknown>;`, the
    description as a doc comment), built from its `inputSchema`. It is shorter
    than the JSON Schema and is exactly what the script calls. A slug that is
    not an identifier is written `tools["stub-upstream"]`.
  - `gateos__run_code {tools, code}`: runs the script and returns its result.
    `tools` lists every tool the script calls by its gateway name
    (`github__list_issues`), and a call to any other is refused before it
    runs (added 2026-12-30). A script can build a tool name at run time, so
    a client cannot see from the code what it will call. With the list the
    client can ask its user about exactly these tools, and "always allow"
    covers them and nothing else. A call without `tools` may use every tool
    of the caller, as before, so clients with an older list keep working;
    a client should then ask each time.
- Scripts are plain JavaScript (async function body, `await` allowed). Each
  tool of the caller is `tools.<connection_slug>.<tool>(args)`, a proxy that
  joins the two parts into the gateway name `{slug}__{tool}`. `console.log`
  is captured. The `return` value is serialized as JSON.
- A tool's value in the script is its `structuredContent` when present, else
  its text content, parsed as JSON when it is JSON. A result with `isError`,
  or a gateway error such as an unknown tool, is thrown as an `Error` the
  script may catch.
- Every `tools.*` call inside the script runs the ordinary `tools/call` path
  for the same caller: ownership check, credential lookup, audit event,
  metrics and span are identical to a direct call (`execute_tool`). Names
  under the reserved `gateos` slug are refused, so a script cannot reach the
  meta tools, and `gateos__call_tool` refuses to wrap `gateos__run_code`.
- Limits per run, refused with an in-band `isError` result when hit: 30 s wall
  time, 64 MiB heap, 50 tool calls, 100 KiB of combined output, 64 KiB of
  code. Each inner tool call also takes one hit from the caller's per
  credential rate limit (60 per minute), the same bucket as `/mcp` requests.
- The engine runs on a blocking thread, one fresh runtime per run, no state
  kept between runs. A tool call is sent to the async side over a channel and
  the script waits for its answer; the time limit covers both the script
  (QuickJS interrupt handler) and the tool calls. No `fetch`, timers, modules, `eval` of host strings or
  file access are registered.
- Both meta tools are handled in every mode, as in ADR-0009, so a stale client
  list keeps working.

## Consequences
- A multi-step task costs one round trip and only the script's output enters
  the model's context.
- A script error or a limit hit returns the log so far, the error and the
  number of tool calls that already ran. Tool calls are not rolled back.
- `handle_tools_call` is split into a function that executes a tool and
  returns its result, and the JSON-RPC wrapper around it, so the script and
  `/mcp` share one path.
- The server image gains QuickJS (C, built by `rquickjs` 0.15.0). Measured on
  an M-series Mac: a clean release build of `rquickjs` alone takes 13 s and a
  minimal binary with it is 1.5 MB.

## Validation
- Unit tests: declaration generation from JSON Schema, output and call
  limits, timeout via the interrupt handler, no globals beyond `tools` and
  `console`.
- `tests/gateway_protocol.rs`: code mode `tools/list` returns the two meta
  tools; a script calling two tools returns their combined result; a script
  naming another user's tool is rejected; a script calling a tool outside its
  `tools` is refused without an audit event; audit has one event per inner call;
  switching back to `full` restores the full list.
