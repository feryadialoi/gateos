//! Gateway protocol integration test: full initialize → tools/list → tools/call
//! flow against the controlled stub upstream (scripts/dev-upstream-mcp.py),
//! plus cross-tenant protocol isolation checks.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use gateos_server::platform::db::{self, Db};

use crate::common::{app_state, connection_input, provision_user, test_database_url, unique};

const STUB_PORT: u16 = 19170;

fn stub_url() -> String {
    format!("http://127.0.0.1:{STUB_PORT}/mcp")
}

/// Spawns the controlled upstream for the test (idempotent-ish: unique port).
async fn spawn_stub() -> bool {
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/dev-upstream-mcp.py");
    let child = std::process::Command::new("python3")
        .arg(script)
        .arg(STUB_PORT.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match child {
        Ok(_) => {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
            true
        }
        Err(_) => false,
    }
}

async fn post_mcp(
    state: &gateos_server::app_state::AppState,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, serde_json::Value, Option<String>) {
    let app = gateos_server::bootstrap::build_router(state.clone());
    let mut builder = Request::builder().method("POST").uri("/mcp");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder.body(Body::from(body.to_string())).expect("request");
    let response = app.oneshot(request).await.expect("router response");
    let status = response.status();
    let session = response
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let body = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("body");
    let json = if body.is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_slice(&body).unwrap_or(serde_json::json!(null))
    };
    (status, json, session)
}

#[tokio::test]
async fn gateway_end_to_end_with_stub_upstream() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let _stub_started = spawn_stub().await;
    let state = app_state(&db_url).await;
    let tag = unique();

    let alice = provision_user(&state.pool, &format!("gw-{tag}@test.local")).await;

    // 1. Unauthenticated request is rejected, on the API too.
    // spec: standalone-mode.AC-002
    let me = gateos_server::bootstrap::build_router(state.clone())
        .oneshot(Request::get("/api/v1/me").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::UNAUTHORIZED);
    let (status, _, _) = post_mcp(
        &state,
        &[],
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 2. Bob creates the connection; Alice gets a token wired to HER account.
    let _bob = provision_user(&state.pool, &format!("gw-bob-{tag}@test.local")).await;
    let (_credential, token) = state
        .gateway_credentials
        .create(alice, "e2e", None)
        .await
        .expect("credential");
    state
        .connections
        .create(
            alice,
            connection_input("Stub Upstream", &stub_url(), "none", None),
        )
        .await
        .expect("connection");

    let auth_value = format!("Bearer {token}");

    // 3. initialize issues a session.
    let (status, response, session) = post_mcp(
        &state,
        &[("Authorization", auth_value.as_str()), ("Content-Type", "application/json")],
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["result"]["protocolVersion"], "2025-06-18");
    let session = session.expect("session id header");

    // 4. Request without session id is rejected (other than initialize).
    let (status, _, _) = post_mcp(
        &state,
        &[("Authorization", auth_value.as_str())],
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 5. tools/list returns the namespaced live upstream tools.
    let (status, response, _) = post_mcp(
        &state,
        &[
            ("Authorization", auth_value.as_str()),
            ("Mcp-Session-Id", session.as_str()),
            ("Content-Type", "application/json"),
        ],
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tools = response["result"]["tools"].as_array().expect("tools array");
    assert!(
        tools
            .iter()
            .any(|t| t["name"] == "stub-upstream__alert_echo"),
        "live upstream tools must be namespaced by connection slug; got {tools:?}"
    );

    // 6. tools/call executes the authorized tool.
    let (status, response, _) = post_mcp(
        &state,
        &[("Authorization", auth_value.as_str()), ("Mcp-Session-Id", session.as_str()), ("Content-Type", "application/json")],
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"stub-upstream__sum","arguments":{"a":40,"b":2}}}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(response["result"]["content"][0]["text"], "42");

    // 7. Foreign namespace is rejected before any upstream call.
    let (status, response, _) = post_mcp(
        &state,
        &[
            ("Authorization", auth_value.as_str()),
            ("Mcp-Session-Id", session.as_str()),
            ("Content-Type", "application/json"),
        ],
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"bobs__tool"}}"#,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "tool errors ride in the JSON-RPC error field"
    );
    assert_eq!(
        response["error"]["code"], -32000,
        "unknown/foreign tool rejected"
    );

    // 8. Notifications are accepted (202) without a response body.
    let (status, _, _) = post_mcp(
        &state,
        &[
            ("Authorization", auth_value.as_str()),
            ("Mcp-Session-Id", session.as_str()),
        ],
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn alice_cannot_call_bobs_tools_through_the_gateway() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let state = app_state(&db_url).await;
    let tag = unique();

    let alice = provision_user(&state.pool, &format!("iso-{tag}@test.local")).await;
    let bob = provision_user(&state.pool, &format!("iso-bob-{tag}@test.local")).await;

    let (_, alice_token) = state
        .gateway_credentials
        .create(alice, "alice", None)
        .await
        .expect("token");

    // Bob registers a connection whose slug Alice could spoof by name.
    state
        .connections
        .create(
            bob,
            connection_input("Iso Probe", "https://upstream.example/mcp", "none", None),
        )
        .await
        .expect("bob connection");

    // Alice's initialize works fine...
    let auth_value = format!("Bearer {alice_token}");
    let (status, _, Some(session)) = post_mcp(
        &state,
        &[
            ("Authorization", auth_value.as_str()),
            ("Content-Type", "application/json"),
        ],
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    )
    .await
    else {
        panic!("initialize should succeed");
    };
    assert_eq!(status, StatusCode::OK);

    // ...but Alice cannot resolve Bob's namespaced tool even by exact slug.
    let (status, response, _) = post_mcp(
        &state,
        &[
            ("Authorization", auth_value.as_str()),
            ("Mcp-Session-Id", session.as_str()),
            ("Content-Type", "application/json"),
        ],
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"iso-probe__secret"}}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        response["error"]["code"], -32000,
        "foreign namespace must be rejected"
    );
    let message = response["error"]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains("unknown tool"),
        "error message must not leak upstream details: {message}"
    );
}

/// Generic request through the full router (management API).
async fn send(
    state: &gateos_server::app_state::AppState,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let app = gateos_server::bootstrap::build_router(state.clone());
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(Body::from(body.unwrap_or_default().to_string()))
        .expect("request");
    let response = app.oneshot(request).await.expect("router response");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("body");
    let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::json!(null));
    (status, json)
}

async fn browser_session(state: &gateos_server::app_state::AppState, user: uuid::Uuid) -> String {
    let session = gateos_server::platform::crypto::generate_token("");
    db::query(
        "INSERT INTO browser_sessions (user_id, token_hash, expires_at) \
         VALUES ($1, $2, $3)",
    )
    .bind(user)
    .bind(gateos_server::platform::crypto::hash_token(&session))
    .bind(time::OffsetDateTime::now_utc() + time::Duration::hours(1))
    .execute(&state.pool)
    .await
    .expect("browser session");
    format!("go_session={session}")
}

/// Text payload of an in-band tool result, parsed as JSON when possible.
fn tool_text(response: &serde_json::Value) -> serde_json::Value {
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    serde_json::from_str(text).unwrap_or(serde_json::json!(text))
}

#[tokio::test]
async fn search_mode_exposes_meta_tools_and_proxies_calls() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let _stub_started = spawn_stub().await;
    let state = app_state(&db_url).await;
    let tag = unique();

    let alice = provision_user(&state.pool, &format!("ts-{tag}@test.local")).await;
    let bob = provision_user(&state.pool, &format!("ts-bob-{tag}@test.local")).await;
    state
        .connections
        .create(
            alice,
            connection_input("Stub Upstream", &stub_url(), "none", None),
        )
        .await
        .expect("alice connection");
    state
        .connections
        .create(bob, connection_input("Bob Stub", &stub_url(), "none", None))
        .await
        .expect("bob connection");

    // A connection named after the gateway never takes the reserved slug.
    let reserved = state
        .connections
        .create(alice, connection_input("GateOS", &stub_url(), "none", None))
        .await
        .expect("reserved-name connection");
    let reserved_slug = reserved["slug"].as_str().unwrap_or_default();
    assert!(
        reserved_slug.starts_with("gateos-"),
        "slug gateos is reserved; got {reserved_slug}"
    );

    // Settings API: default full, then switch Alice to search.
    let cookie = browser_session(&state, alice).await;
    let (status, body) = send(
        &state,
        "GET",
        "/api/v1/me/gateway-settings",
        &[("Cookie", cookie.as_str())],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["tool_exposure"], "full");
    let (status, body) = send(
        &state,
        "PUT",
        "/api/v1/me/gateway-settings",
        &[
            ("Cookie", cookie.as_str()),
            ("Content-Type", "application/json"),
        ],
        Some(r#"{"tool_exposure":"search"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["tool_exposure"], "search");
    let (status, _) = send(&state, "GET", "/api/v1/me/gateway-settings", &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Alice's MCP session.
    let (_, token) = state
        .gateway_credentials
        .create(alice, "ts", None)
        .await
        .expect("credential");
    let auth = format!("Bearer {token}");
    let (_, _, session) = post_mcp(
        &state,
        &[("Authorization", auth.as_str())],
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    )
    .await;
    let session = session.expect("session id");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Mcp-Session-Id", session.as_str()),
        ("Content-Type", "application/json"),
    ];

    // 1. tools/list returns exactly the two meta tools.
    let (status, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = response["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["gateos__search_tools", "gateos__call_tool"]);

    // 2. Search finds Alice's stub tool with its schema, never Bob's.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"gateos__search_tools","arguments":{"query":"sum","limit":20}}}"#,
    )
    .await;
    assert_eq!(response["result"]["isError"], false);
    let found = tool_text(&response);
    let found_names: Vec<&str> = found["tools"]
        .as_array()
        .expect("search tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(found_names.contains(&"stub-upstream__sum"), "got {found}");
    assert!(found["tools"][0]["inputSchema"].is_object());
    assert!(
        !found_names.iter().any(|n| n.starts_with("bob-stub")),
        "search must stay inside the caller's catalog: {found_names:?}"
    );

    // 3. call_tool executes through the ordinary routing.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"gateos__call_tool","arguments":{"name":"stub-upstream__sum","arguments":{"a":40,"b":2}}}}"#,
    )
    .await;
    assert_eq!(response["result"]["content"][0]["text"], "42");

    // 4. call_tool cannot reach Bob's tools.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"gateos__call_tool","arguments":{"name":"bob-stub__sum","arguments":{"a":1,"b":1}}}}"#,
    )
    .await;
    assert_eq!(response["error"]["code"], -32000, "foreign tool rejected");

    // 5. call_tool refuses to wrap a meta tool.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"gateos__call_tool","arguments":{"name":"gateos__call_tool"}}}"#,
    )
    .await;
    assert_eq!(response["result"]["isError"], true);

    // 6. Direct tools/call with a real name still works in search mode.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"stub-upstream__sum","arguments":{"a":2,"b":3}}}"#,
    )
    .await;
    assert_eq!(response["result"]["content"][0]["text"], "5");

    // 7. Back to full: tools/list is the whole catalog again.
    let (status, _) = send(
        &state,
        "PUT",
        "/api/v1/me/gateway-settings",
        &[
            ("Cookie", cookie.as_str()),
            ("Content-Type", "application/json"),
        ],
        Some(r#"{"tool_exposure":"full"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":8,"method":"tools/list"}"#,
    )
    .await;
    let names: Vec<&str> = response["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"stub-upstream__sum"));
    assert!(!names.contains(&"gateos__search_tools"));
}

#[tokio::test]
async fn code_mode_runs_programs_through_the_callers_tools() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let _stub_started = spawn_stub().await;
    let state = app_state(&db_url).await;
    let tag = unique();

    let alice = provision_user(&state.pool, &format!("cm-{tag}@test.local")).await;
    let bob = provision_user(&state.pool, &format!("cm-bob-{tag}@test.local")).await;
    let connection = state
        .connections
        .create(
            alice,
            connection_input("Stub Upstream", &stub_url(), "none", None),
        )
        .await
        .expect("alice connection");
    let connection_id: uuid::Uuid = connection["id"]
        .as_str()
        .and_then(|id| id.parse().ok())
        .expect("connection id");
    state
        .connections
        .create(bob, connection_input("Bob Stub", &stub_url(), "none", None))
        .await
        .expect("bob connection");

    let cookie = browser_session(&state, alice).await;
    let settings_headers = [
        ("Cookie", cookie.as_str()),
        ("Content-Type", "application/json"),
    ];
    let (status, body) = send(
        &state,
        "PUT",
        "/api/v1/me/gateway-settings",
        &settings_headers,
        Some(r#"{"tool_exposure":"code"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["tool_exposure"], "code");

    let (_, token) = state
        .gateway_credentials
        .create(alice, "cm", None)
        .await
        .expect("credential");
    let auth = format!("Bearer {token}");
    let (_, _, session) = post_mcp(
        &state,
        &[("Authorization", auth.as_str())],
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    )
    .await;
    let session = session.expect("session id");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Mcp-Session-Id", session.as_str()),
        ("Content-Type", "application/json"),
    ];
    let call = |id: u32, name: &str, arguments: serde_json::Value| {
        serde_json::json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        })
        .to_string()
    };

    // 1. tools/list returns search and run_code.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    )
    .await;
    let names: Vec<&str> = response["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["gateos__search_tools", "gateos__run_code"]);

    // 2. Search answers with a TypeScript declaration.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        &call(
            3,
            "gateos__search_tools",
            serde_json::json!({ "query": "sum" }),
        ),
    )
    .await;
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(
        text.contains(r#"tools["stub-upstream"].sum(args: "#),
        "got {text}"
    );

    // 3. A program calls two tools and returns only the combined result.
    let audit_before = audit_count(&state.pool, connection_id).await;
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        &call(
            4,
            "gateos__run_code",
            serde_json::json!({ "code": "const a = await tools['stub-upstream'].sum({ a: 40, b: 2 });\n\
                      const b = await tools['stub-upstream'].sum({ a: a, b: 8 });\n\
                      console.log('first', a);\n\
                      return { a, b };" }),
        ),
    )
    .await;
    assert_eq!(response["result"]["isError"], false, "{response}");
    let run = tool_text(&response);
    assert_eq!(run["result"], serde_json::json!({ "a": 42, "b": 50 }));
    assert_eq!(run["tool_calls"], 2);
    assert_eq!(run["logs"], "first 42\n");
    // Each inner call is audited like a direct call.
    assert_eq!(
        audit_count(&state.pool, connection_id).await,
        audit_before + 2
    );

    // A program that names its tools reaches only those, however it writes
    // the call; a refused one never runs.
    let named = |tools: serde_json::Value| {
        let code = "const at = 'stub-' + 'upstream';\n\
                    return await tools[at]['su' + 'm']({ a: 1, b: 2 });";
        serde_json::json!({ "tools": tools, "code": code })
    };
    let audit_before = audit_count(&state.pool, connection_id).await;
    let mut runs = Vec::new();
    for tools in [
        serde_json::json!(["stub-upstream__other"]),
        serde_json::json!([]),
        serde_json::json!("stub-upstream__sum"),
        serde_json::json!(["stub-upstream__sum"]),
    ] {
        let body = call(41, "gateos__run_code", named(tools));
        let (_, response, _) = post_mcp(&state, &headers, &body).await;
        let text = response["result"]["content"][0]["text"].to_string();
        runs.push((response["result"]["isError"] == true, text));
    }
    let failed: Vec<bool> = runs.iter().map(|(failed, _)| *failed).collect();
    assert_eq!(failed, [true, true, true, false], "{runs:?}");
    assert!(
        runs[0].1.contains("stub-upstream__sum is not in"),
        "{runs:?}"
    );
    assert!(runs[2].1.contains("must be a list"), "{runs:?}");
    assert_eq!(
        audit_count(&state.pool, connection_id).await,
        audit_before + 1
    );

    // 4. Bob's tools are out of reach.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        &call(
            5,
            "gateos__run_code",
            serde_json::json!({ "code": "return await tools['bob-stub'].sum({ a: 1, b: 1 });" }),
        ),
    )
    .await;
    assert_eq!(response["result"]["isError"], true);
    let run = tool_text(&response);
    assert!(
        run["error"]
            .as_str()
            .unwrap_or_default()
            .contains("unknown tool"),
        "{run}"
    );

    // 5. call_tool refuses to wrap run_code.
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        &call(
            6,
            "gateos__call_tool",
            serde_json::json!({ "name": "gateos__run_code", "arguments": { "code": "return 1" } }),
        ),
    )
    .await;
    assert_eq!(response["result"]["isError"], true);

    // 6. Back to full: the whole catalog again.
    let (status, _) = send(
        &state,
        "PUT",
        "/api/v1/me/gateway-settings",
        &settings_headers,
        Some(r#"{"tool_exposure":"full"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, response, _) = post_mcp(
        &state,
        &headers,
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#,
    )
    .await;
    let names: Vec<&str> = response["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"stub-upstream__sum"));
    assert!(!names.contains(&"gateos__run_code"));
}

async fn audit_count(pool: &Db, connection_id: uuid::Uuid) -> i64 {
    db::query_scalar(
        "SELECT count(*) FROM audit_events WHERE action = 'gateway.tool_executed' AND resource_id = $1",
    )
    .bind(connection_id)
    .fetch_one(pool)
    .await
    .expect("audit count")
}
