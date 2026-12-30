//! Gateway code mode (ADR-0010): the agent sends a short JavaScript program
//! with `gateos__run_code`; the gateway runs it in an embedded QuickJS
//! sandbox and only the program's return value and logs go back.
//!
//! The sandbox has no network, file, timer or module access. Its only way out
//! is `tools.<connection_slug>.<tool>(args)`, which sends the call back to the
//! async side, where it runs the ordinary tools/call path for the same caller.
//! QuickJS is not `Send`, so each run gets a fresh runtime on a blocking
//! thread; tool calls cross over a channel and the script waits for each.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{Context, Ctx, Function, Promise, Runtime};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::modules::catalog::AggregatedTool;

pub const RUN_CODE: &str = "gateos__run_code";

/// Wall time of one run, tool calls included.
pub const MAX_RUN_TIME: Duration = Duration::from_secs(30);
/// QuickJS heap limit.
const MAX_HEAP_BYTES: usize = 64 * 1024 * 1024;
const MAX_STACK_BYTES: usize = 1024 * 1024;
/// Tool calls one run may make.
pub const MAX_TOOL_CALLS: usize = 50;
/// Combined size of the logs and the returned value.
pub const MAX_OUTPUT_BYTES: usize = 100 * 1024;
/// Longest program accepted.
const MAX_CODE_BYTES: usize = 64 * 1024;

/// A tool call from the script, answered on `reply`.
pub struct ToolRequest {
    pub name: String,
    pub arguments: Value,
    pub reply: std::sync::mpsc::Sender<Result<Value, String>>,
}

/// What one run produced. `error` is set when the script threw, ran out of
/// time or memory, or hit a limit; logs and calls made so far are kept.
#[derive(Debug, Default)]
pub struct RunOutcome {
    pub result: Option<Value>,
    pub logs: String,
    pub tool_calls: usize,
    pub error: Option<String>,
}

impl RunOutcome {
    fn failed(error: String) -> Self {
        Self {
            error: Some(error),
            ..Self::default()
        }
    }

    /// The text the model reads.
    pub fn to_text(&self) -> String {
        let mut body = json!({ "tool_calls": self.tool_calls });
        if let Some(result) = &self.result {
            body["result"] = result.clone();
        }
        if !self.logs.is_empty() {
            body["logs"] = json!(self.logs);
        }
        if let Some(error) = &self.error {
            body["error"] = json!(error);
        }
        serde_json::to_string_pretty(&body).unwrap_or_else(|_| "{}".into())
    }
}

/// Runs `code` for at most `max_time` (the gateway passes `MAX_RUN_TIME`),
/// sending each tool call to `calls`. The receiver side runs the calls (see
/// the gateway handler) and must keep answering until this returns. Blocks
/// the calling thread: call it from `spawn_blocking`.
pub fn run_blocking(
    code: &str,
    calls: mpsc::Sender<ToolRequest>,
    max_time: Duration,
) -> RunOutcome {
    if code.len() > MAX_CODE_BYTES {
        return RunOutcome::failed(format!("code is longer than {MAX_CODE_BYTES} bytes"));
    }
    let deadline = Instant::now() + max_time;

    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(e) => return RunOutcome::failed(format!("sandbox failed to start: {e}")),
    };
    runtime.set_memory_limit(MAX_HEAP_BYTES);
    runtime.set_max_stack_size(MAX_STACK_BYTES);
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let context = match Context::full(&runtime) {
        Ok(context) => context,
        Err(e) => return RunOutcome::failed(format!("sandbox failed to start: {e}")),
    };

    let state = Rc::new(RefCell::new(RunOutcome::default()));
    let program = wrap_program(code);

    let finished: Result<String, String> = context.with(|ctx| {
        install_host(&ctx, state.clone(), calls, deadline, max_time).map_err(|e| e.to_string())?;
        let evaluated = ctx
            .eval::<Promise, _>(program.as_bytes())
            .and_then(|promise| promise.finish::<String>());
        evaluated.map_err(|e| exception_text(&ctx, e))
    });

    let mut outcome = state.take();
    match finished {
        Ok(settled) => match serde_json::from_str::<Value>(&settled) {
            Ok(Value::Object(mut map)) => {
                if let Some(error) = map.remove("error") {
                    outcome.error = Some(error.as_str().unwrap_or_default().to_string());
                } else {
                    outcome.result = Some(map.remove("ok").unwrap_or(Value::Null));
                }
            }
            _ => outcome.error = Some("the program's result could not be read".into()),
        },
        Err(error) => {
            outcome.error = Some(if Instant::now() >= deadline {
                format!("stopped after {} s", max_time.as_secs_f32())
            } else {
                error
            });
        }
    }

    let result_len = outcome.result.as_ref().map_or(0, |r| r.to_string().len());
    if outcome.logs.len() + result_len > MAX_OUTPUT_BYTES {
        outcome.result = None;
        outcome.error.get_or_insert_with(|| {
            format!("output is larger than {MAX_OUTPUT_BYTES} bytes; return less")
        });
    }
    outcome
}

/// The program as an async function body. Settles to a JSON string: `{ok}`
/// with the return value, or `{error}` with what was thrown.
fn wrap_program(code: &str) -> String {
    format!(
        "{PRELUDE}\n(async () => {{\n{code}\n}})().then(\
         (v) => JSON.stringify({{ ok: v === undefined ? null : v }}),\
         (e) => JSON.stringify({{ error: (e && e.stack) ? String(e) + \"\\n\" + e.stack : String(e) }}))"
    )
}

/// `tools` and `console`, built on the two host functions.
const PRELUDE: &str = r#"
const tools = new Proxy({}, {
  get(_, slug) {
    if (typeof slug !== "string" || slug === "then") return undefined;
    return new Proxy({}, {
      get(_, tool) {
        if (typeof tool !== "string" || tool === "then") return undefined;
        return async (args) => {
          const reply = JSON.parse(__gateos_call(slug + "__" + tool, JSON.stringify(args === undefined ? {} : args)));
          if ("error" in reply) throw new Error(reply.error);
          return reply.ok;
        };
      },
    });
  },
});
const console = {
  log: (...items) => __gateos_log(items.map((i) => typeof i === "string" ? i : JSON.stringify(i)).join(" ")),
};
console.error = console.log;
console.warn = console.log;
console.info = console.log;
"#;

fn install_host<'js>(
    ctx: &Ctx<'js>,
    state: Rc<RefCell<RunOutcome>>,
    calls: mpsc::Sender<ToolRequest>,
    deadline: Instant,
    max_time: Duration,
) -> rquickjs::Result<()> {
    let globals = ctx.globals();

    let log_state = state.clone();
    globals.set(
        "__gateos_log",
        Function::new(ctx.clone(), move |line: String| {
            let mut state = log_state.borrow_mut();
            if state.logs.len() <= MAX_OUTPUT_BYTES {
                state.logs.push_str(&line);
                state.logs.push('\n');
            }
        })?,
    )?;

    globals.set(
        "__gateos_call",
        Function::new(ctx.clone(), move |name: String, arguments: String| {
            let reply = call_tool(&state, &calls, deadline, max_time, name, &arguments);
            match reply {
                Ok(value) => json!({ "ok": value }),
                Err(error) => json!({ "error": error }),
            }
            .to_string()
        })?,
    )?;
    Ok(())
}

fn call_tool(
    state: &Rc<RefCell<RunOutcome>>,
    calls: &mpsc::Sender<ToolRequest>,
    deadline: Instant,
    max_time: Duration,
    name: String,
    arguments: &str,
) -> Result<Value, String> {
    if name.starts_with(&format!("{}__", super::toolsearch::RESERVED_SLUG)) {
        return Err(format!("{name} cannot be called from a program"));
    }
    {
        let mut state = state.borrow_mut();
        if state.tool_calls >= MAX_TOOL_CALLS {
            return Err(format!(
                "a program may make at most {MAX_TOOL_CALLS} tool calls"
            ));
        }
        state.tool_calls += 1;
    }
    let arguments: Value =
        serde_json::from_str(arguments).map_err(|e| format!("arguments are not JSON: {e}"))?;
    if !arguments.is_object() {
        return Err("arguments must be an object".into());
    }

    let (reply, answer) = std::sync::mpsc::channel();
    calls
        .blocking_send(ToolRequest {
            name,
            arguments,
            reply,
        })
        .map_err(|_| "the gateway stopped the program".to_string())?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    answer
        .recv_timeout(remaining)
        .map_err(|_| format!("stopped after {} s", max_time.as_secs_f32()))?
}

fn exception_text(ctx: &Ctx<'_>, error: rquickjs::Error) -> String {
    if !error.is_exception() {
        return error.to_string();
    }
    let thrown = ctx.catch();
    if let Some(object) = thrown.as_object() {
        let message: Option<String> = object.get("message").ok();
        let name: Option<String> = object.get("name").ok();
        if let Some(message) = message {
            return match name {
                Some(name) if !name.is_empty() => format!("{name}: {message}"),
                _ => message,
            };
        }
    }
    thrown
        .as_string()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_else(|| "the program failed".into())
}

/// What a script sees as a tool's return value: `structuredContent` when the
/// tool sent one, else its text (parsed as JSON when it is JSON). A result
/// with `isError` becomes a thrown error.
pub fn script_value(result: &Value) -> Result<Value, String> {
    let texts: Vec<&str> = result["content"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| item["type"] == "text")
                .filter_map(|item| item["text"].as_str())
                .collect()
        })
        .unwrap_or_default();
    if result["isError"] == true {
        return Err(if texts.is_empty() {
            "the tool reported an error".into()
        } else {
            texts.join("\n")
        });
    }
    if let Some(structured) = result.get("structuredContent")
        && !structured.is_null()
    {
        return Ok(structured.clone());
    }
    let as_value = |text: &str| serde_json::from_str(text).unwrap_or_else(|_| json!(text));
    Ok(match texts.as_slice() {
        [] => result.get("content").cloned().unwrap_or(Value::Null),
        [one] => as_value(one),
        many => Value::Array(many.iter().map(|t| as_value(t)).collect()),
    })
}

/// The tools a call says its program uses, by gateway name. `None` when it
/// does not say: the program may then call every tool of the caller.
pub fn named_tools(arguments: Option<&Value>) -> Result<Option<Vec<String>>, String> {
    let named = arguments.and_then(|a| a.get("tools"));
    let Some(named) = named.filter(|named| !named.is_null()) else {
        return Ok(None);
    };
    let names = named.as_array().and_then(|names| {
        let names = names.iter().map(|name| name.as_str().map(str::to_owned));
        names.collect::<Option<Vec<_>>>()
    });
    names
        .map(Some)
        .ok_or_else(|| "tools must be a list of tool names, e.g. [\"github__list_issues\"]".into())
}

/// Why a program that named its tools may not call `name`. Whoever approved
/// the call saw only the named ones.
pub fn not_named(named: Option<&[String]>, name: &str) -> Option<String> {
    let named = named?;
    if named.iter().any(|allowed| allowed == name) {
        return None;
    }
    Some(format!(
        "{name} is not in the `tools` of this call; run it again with \"{name}\" in `tools`"
    ))
}

/// tools/list entries for code mode.
pub fn meta_tool_entries(servers: &[String]) -> Vec<Value> {
    let catalog_hint = if servers.is_empty() {
        "No connections are enabled yet.".to_string()
    } else {
        format!("Connected servers: {}.", servers.join(", "))
    };
    vec![
        json!({
            "name": super::toolsearch::SEARCH_TOOL,
            "title": "Search tools",
            "description": format!(
                "Search the tools available through this gateway. Returns each match as a \
                 TypeScript declaration to call from {RUN_CODE}. Use `select:name1,name2` to \
                 fetch exact tool names. {catalog_hint}"
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Keywords describing the task, e.g. \"github pull request comment\", or select:name1,name2 for exact names."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": super::toolsearch::MAX_LIMIT,
                        "description": format!("Maximum matches to return (default {}).", super::toolsearch::DEFAULT_LIMIT)
                    }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": RUN_CODE,
            "title": "Run code",
            "description": format!(
                "Run a JavaScript program that calls tools, and get back only what it returns \
                 and logs. The code is the body of an async function: `await` tool calls and \
                 `return` the result. Call tools as `await tools.<server>.<tool>(args)`, \
                 declarations from {}. List every tool the program calls in `tools` as \
                 `<server>__<tool>`; any other call is refused. A tool's JSON text comes back parsed; a tool error is \
                 thrown. console.log is captured. No network, files or timers. Limits: {} s, \
                 {MAX_TOOL_CALLS} tool calls, {} KiB of output. {catalog_hint}",
                super::toolsearch::SEARCH_TOOL,
                MAX_RUN_TIME.as_secs(),
                MAX_OUTPUT_BYTES / 1024,
            ),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tools": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Every tool the program calls, as <server>__<tool>, e.g. [\"github__list_issues\"]. The person approves these."
                    },
                    "code": {
                        "type": "string",
                        "description": "Body of an async function, e.g. const r = await tools.github.list_issues({ state: \"open\" }); return r.length;"
                    }
                },
                "required": ["tools", "code"]
            }
        }),
    ]
}

/// The search tool's text in code mode: one TypeScript declaration per match.
pub fn search_result(matches: &[&AggregatedTool], total: usize, servers: &[String]) -> String {
    if matches.is_empty() {
        return format!(
            "// No tool matched. Try other keywords. Connected servers: {}.",
            if servers.is_empty() {
                "none".to_string()
            } else {
                servers.join(", ")
            }
        );
    }
    let mut out = format!(
        "// {} of {total} matches. Call them inside {RUN_CODE}.\n",
        matches.len()
    );
    for tool in matches {
        out.push('\n');
        out.push_str(&declaration(tool));
        out.push('\n');
    }
    out
}

/// `/** description */ tools.slug.tool(args: {...}): Promise<unknown>;`
pub fn declaration(tool: &AggregatedTool) -> String {
    let mut out = String::new();
    let description = tool.description.trim();
    if !description.is_empty() {
        out.push_str("/** ");
        out.push_str(&description.replace("*/", "* /").replace('\n', "\n * "));
        out.push_str(" */\n");
    }
    let tool_part = tool
        .gateway_tool_name
        .strip_prefix(&format!("{}__", tool.connection_slug))
        .unwrap_or(&tool.tool_name);
    out.push_str(&format!(
        "tools{}{}(args: {}): Promise<unknown>;",
        accessor(&tool.connection_slug),
        accessor(tool_part),
        ts_type(&tool.input_schema, 0)
    ));
    out
}

fn accessor(key: &str) -> String {
    let mut chars = key.chars();
    let identifier = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if identifier {
        format!(".{key}")
    } else {
        format!("[{}]", json!(key))
    }
}

fn property_name(key: &str) -> String {
    let mut chars = key.chars();
    let identifier = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if identifier {
        key.to_string()
    } else {
        json!(key).to_string()
    }
}

/// A TypeScript type for a JSON Schema, close enough to write a call.
fn ts_type(schema: &Value, depth: usize) -> String {
    if depth > 6 {
        return "unknown".into();
    }
    if let Some(values) = schema["enum"].as_array() {
        let literals: Vec<String> = values.iter().map(Value::to_string).collect();
        if !literals.is_empty() {
            return literals.join(" | ");
        }
    }
    if let Some(constant) = schema.get("const") {
        return constant.to_string();
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(options) = schema[key].as_array() {
            let types: Vec<String> = options.iter().map(|o| ts_type(o, depth + 1)).collect();
            if !types.is_empty() {
                return types.join(" | ");
            }
        }
    }
    let kind = match &schema["type"] {
        Value::String(kind) => kind.as_str(),
        Value::Array(kinds) => {
            let types: Vec<String> = kinds
                .iter()
                .filter_map(Value::as_str)
                .map(|k| ts_type(&json!({ "type": k, "items": schema["items"], "properties": schema["properties"], "required": schema["required"] }), depth + 1))
                .collect();
            return if types.is_empty() {
                "unknown".into()
            } else {
                types.join(" | ")
            };
        }
        _ if schema["properties"].is_object() => "object",
        _ => "",
    };
    match kind {
        "string" => "string".into(),
        "number" | "integer" => "number".into(),
        "boolean" => "boolean".into(),
        "null" => "null".into(),
        "array" => {
            let item = ts_type(&schema["items"], depth + 1);
            if item.contains(' ') {
                format!("Array<{item}>")
            } else {
                format!("{item}[]")
            }
        }
        "object" => {
            let Some(properties) = schema["properties"].as_object() else {
                return "Record<string, unknown>".into();
            };
            if properties.is_empty() {
                return "{}".into();
            }
            let required: Vec<&str> = schema["required"]
                .as_array()
                .map(|r| r.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let fields: Vec<String> = properties
                .iter()
                .map(|(key, value)| {
                    let optional = if required.contains(&key.as_str()) {
                        ""
                    } else {
                        "?"
                    };
                    format!(
                        "{}{optional}: {}",
                        property_name(key),
                        ts_type(value, depth + 1)
                    )
                })
                .collect();
            format!("{{ {} }}", fields.join("; "))
        }
        _ => "unknown".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    /// Runs a program with a fake tool side: `sum` adds, `fail` errors.
    async fn run(code: &str) -> RunOutcome {
        run_for(code, MAX_RUN_TIME).await
    }

    async fn run_for(code: &str, max_time: Duration) -> RunOutcome {
        let (tx, mut rx) = mpsc::channel::<ToolRequest>(1);
        let code = code.to_string();
        let mut handle = tokio::task::spawn_blocking(move || run_blocking(&code, tx, max_time));
        loop {
            tokio::select! {
                outcome = &mut handle => return outcome.expect("join"),
                Some(request) = rx.recv() => {
                    let answer = match request.name.as_str() {
                        "stub__sum" => Ok(json!(request.arguments["a"].as_i64().unwrap_or(0)
                            + request.arguments["b"].as_i64().unwrap_or(0))),
                        "stub__fail" => Err("upstream said no".to_string()),
                        other => Err(format!("unknown tool: {other}")),
                    };
                    let _ = request.reply.send(answer);
                }
            }
        }
    }

    #[tokio::test]
    async fn returns_the_value_and_counts_calls() {
        let outcome = run("const a = await tools.stub.sum({ a: 40, b: 2 });\n\
             const b = await tools.stub.sum({ a: 1, b: 1 });\n\
             console.log('sums', a, b);\n\
             return { total: a + b };")
        .await;
        assert_eq!(outcome.error, None);
        assert_eq!(outcome.result, Some(json!({ "total": 44 })));
        assert_eq!(outcome.tool_calls, 2);
        assert_eq!(outcome.logs, "sums 42 2\n");
    }

    #[tokio::test]
    async fn a_tool_error_is_thrown_and_catchable() {
        let outcome =
            run("try { await tools.stub.fail({}); } catch (e) { return 'caught: ' + e.message; }")
                .await;
        assert_eq!(outcome.result, Some(json!("caught: upstream said no")));

        let outcome = run("await tools.stub.fail({});").await;
        assert!(
            outcome
                .error
                .as_deref()
                .unwrap()
                .contains("upstream said no"),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn meta_tools_are_not_reachable() {
        let outcome = run("return await tools.gateos.call_tool({ name: 'stub__sum' });").await;
        assert!(
            outcome
                .error
                .as_deref()
                .unwrap()
                .contains("cannot be called"),
            "{outcome:?}"
        );
        assert_eq!(outcome.tool_calls, 0);
    }

    #[tokio::test]
    async fn tool_call_limit_is_enforced() {
        let outcome =
            run("for (let i = 0; i < 60; i++) { await tools.stub.sum({ a: i, b: 0 }); }").await;
        assert_eq!(outcome.tool_calls, MAX_TOOL_CALLS);
        assert!(
            outcome.error.as_deref().unwrap().contains("at most"),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn output_limit_is_enforced() {
        let outcome = run("return 'x'.repeat(200 * 1024);").await;
        assert_eq!(outcome.result, None);
        assert!(outcome.error.as_deref().unwrap().contains("output"));
    }

    #[tokio::test]
    async fn syntax_errors_are_reported() {
        let outcome = run("return (;").await;
        assert!(
            outcome.error.as_deref().unwrap().contains("SyntaxError"),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn no_host_access_beyond_tools_and_console() {
        let outcome = run(
            "return [typeof fetch, typeof require, typeof setTimeout, typeof std, typeof os, typeof process];",
        )
        .await;
        assert_eq!(
            outcome.result,
            Some(json!([
                "undefined",
                "undefined",
                "undefined",
                "undefined",
                "undefined",
                "undefined"
            ]))
        );
    }

    #[tokio::test]
    async fn time_limit_stops_a_busy_loop() {
        let started = Instant::now();
        let outcome = run_for("while (true) {}", Duration::from_millis(200)).await;
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(outcome.error.as_deref(), Some("stopped after 0.2 s"));
    }

    #[tokio::test]
    async fn memory_limit_stops_the_program() {
        let outcome = run("const a = []; while (true) { a.push('x'.repeat(1024 * 1024)); }").await;
        assert!(outcome.error.is_some(), "{outcome:?}");
    }

    #[test]
    fn script_value_unwraps_tool_results() {
        let text =
            |t: &str| json!({ "content": [{ "type": "text", "text": t }], "isError": false });
        assert_eq!(script_value(&text("42")), Ok(json!(42)));
        assert_eq!(script_value(&text("hello")), Ok(json!("hello")));
        assert_eq!(
            script_value(&json!({ "content": [], "structuredContent": { "a": 1 } })),
            Ok(json!({ "a": 1 }))
        );
        assert_eq!(
            script_value(
                &json!({ "content": [{ "type": "text", "text": "bad" }], "isError": true })
            ),
            Err("bad".to_string())
        );
    }

    #[test]
    fn a_program_that_names_its_tools_may_call_only_those() {
        let named = |arguments: Value| named_tools(Some(&arguments));
        assert_eq!(named(json!({ "code": "1" })), Ok(None));
        assert_eq!(named(json!({ "tools": null })), Ok(None));
        assert!(named(json!({ "tools": "github__list" })).is_err());
        assert!(named(json!({ "tools": ["github__list", 1] })).is_err());

        let one = named(json!({ "tools": ["github__list"] })).unwrap();
        assert_eq!(not_named(one.as_deref(), "github__list"), None);
        // Only the exact name counts.
        for other in ["github__list_all", "github__lis", "GitHub__list", "x__list"] {
            let why = not_named(one.as_deref(), other).unwrap();
            assert!(why.contains(other), "{why}");
        }
        // None named is none allowed; not saying it allows all, as before.
        assert!(not_named(Some(&[]), "github__list").is_some());
        assert_eq!(not_named(None, "github__list"), None);
    }

    #[test]
    fn declarations_from_schemas() {
        let tool = AggregatedTool {
            connection_id: Uuid::nil(),
            connection_slug: "stub-upstream".into(),
            connection_name: "Stub Upstream".into(),
            gateway_tool_name: "stub-upstream__sum".into(),
            tool_name: "sum".into(),
            title: None,
            description: "Adds two integers".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "a": { "type": "integer" },
                    "b": { "type": "integer" },
                    "mode": { "enum": ["fast", "exact"] },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "x-y": { "type": ["string", "null"] }
                },
                "required": ["a", "b"]
            }),
        };
        assert_eq!(
            declaration(&tool),
            "/** Adds two integers */\n\
             tools[\"stub-upstream\"].sum(args: { a: number; b: number; mode?: \"fast\" | \"exact\"; tags?: string[]; \"x-y\"?: string | null }): Promise<unknown>;"
        );
    }
}
