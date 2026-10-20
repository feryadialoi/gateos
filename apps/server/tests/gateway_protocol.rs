//! Gateway protocol integration test: full initialize → tools/list → tools/call
//! flow against the controlled stub upstream (scripts/dev-upstream-mcp.py),
//! plus cross-tenant protocol isolation checks.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use common::{app_state, connection_input, provision_user, test_database_url, unique};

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
    state: &stein_gate_server::app_state::AppState,
    headers: &[(&str, &str)],
    body: &str,
) -> (StatusCode, serde_json::Value, Option<String>) {
    let app = stein_gate_server::bootstrap::build_router(state.clone());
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
        eprintln!("skipping: STEIN_GATE_TEST_DATABASE_URL not set");
        return;
    };
    let _stub_started = spawn_stub().await;
    let state = app_state(&db_url).await;
    let tag = unique();

    let alice = provision_user(&state.pool, &format!("gw-{tag}@test.local")).await;

    // 1. Unauthenticated request is rejected.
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
        eprintln!("skipping: STEIN_GATE_TEST_DATABASE_URL not set");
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
