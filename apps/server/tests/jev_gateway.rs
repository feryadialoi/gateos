//! Builtin connection integration test: a builtin://jev connection flows
//! through the same create → gateway contract as remote servers — tools/list
//! shows the namespaced builtin catalog, tools/call executes in-process via
//! the stubbed System One provider, and cross-tenant namespaces stay closed.

mod common;

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use common::{app_state, connection_input, provision_user, test_database_url, unique};
use serde_json::Value;
use tower::ServiceExt;

struct Stub {
    /// Status/body per attempt: first entry for call 1, second for call 2.
    replies: Mutex<Vec<(StatusCode, Value)>>,
}

/// Spawns a stub System One provider on an ephemeral port.
async fn spawn_stub(replies: Vec<(StatusCode, Value)>) -> String {
    let shared = Arc::new(Stub {
        replies: Mutex::new(replies),
    });
    let state = shared.clone();
    let app = axum::Router::new()
        .route(
            "/v1/systemone",
            axum::routing::post(|state: axum::extract::State<Arc<Stub>>| async move {
                let mut replies = state.replies.lock().unwrap();
                let (status, body) = if replies.is_empty() {
                    (
                        axum::http::StatusCode::OK,
                        serde_json::json!({"model": "jev-1.14.0"}),
                    )
                } else {
                    replies.remove(0)
                };
                (status, body.to_string())
            }),
        )
        .route(
            "/v1/models",
            axum::routing::get(|| async { axum::http::StatusCode::OK }),
        )
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve stub");
    });
    format!("http://{addr}")
}

async fn post_mcp(
    state: &gateos_server::app_state::AppState,
    headers: &[(&str, String)],
    body: &str,
) -> (StatusCode, serde_json::Value, Option<String>) {
    let app = gateos_server::bootstrap::build_router(state.clone());
    let mut builder = axum::http::Request::builder().method("POST").uri("/mcp");
    for (name, value) in headers {
        builder = builder.header(*name, value.clone());
    }
    let request = builder
        .body(axum::body::Body::from(body.to_string()))
        .expect("request");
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

fn noul(probability: f64) -> serde_json::Value {
    serde_json::json!({
        "model": "jev-1.14.0",
        "answers": {"condition": {"type": "noul", "noul": probability}}
    })
}

#[tokio::test]
async fn builtin_connection_route_through_the_gateway_per_user() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let provider_base = spawn_stub(vec![(StatusCode::OK, noul(0.9))]).await;
    let mut state = app_state(&db_url).await;
    // Point the gateway's builtin provider at the ephemeral stub.
    state.jev = Arc::new(gateos_server::modules::jev::JevProvider::new(
        &provider_base,
        "jev-latest",
    ));
    let tag = unique();
    let alice = provision_user(&state.pool, &format!("jev-alice-{tag}@test.local")).await;
    let bob = provision_user(&state.pool, &format!("jev-bob-{tag}@test.local")).await;

    // Bearer auth is mandatory for builtin connections.
    let rejected = state
        .connections
        .create(
            alice,
            connection_input("Jev", "builtin://jev", "none", None),
        )
        .await
        .expect_err("builtin without credential must fail");
    assert!(rejected.to_string().contains("bearer"), "{rejected}");

    let alice_connection = state
        .connections
        .create(
            alice,
            connection_input("Jev", "builtin://jev", "bearer", Some("ts_live_test_key")),
        )
        .await
        .expect("builtin connection");
    assert_eq!(alice_connection["transport_type"], "builtin");
    assert_eq!(alice_connection["has_credential"], true);

    let alice_token = state
        .gateway_credentials
        .create(alice, "e2e", None)
        .await
        .expect("credential")
        .1;
    let bob_token = state
        .gateway_credentials
        .create(bob, "e2e", None)
        .await
        .expect("credential")
        .1;

    // Alice's gateway lists the builtin catalog namespaced under her slug.
    let (status, response, session) = initialize_and_list(&state, &alice_token).await;
    assert_eq!(status, StatusCode::OK);
    let tools: Vec<&str> = response["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    for name in [
        "jev__jev_classify",
        "jev__jev_check",
        "jev__jev_score",
        "jev__jev_rank",
        "jev__jev_ask",
        "jev__jev_health",
    ] {
        assert!(tools.contains(&name), "missing {name} in {tools:?}");
    }

    // Alice calls her own builtin tool: executed in-process against the stub.
    let session = session.expect("session id");
    let (status, response, _) = post_mcp(
        &state,
        &[("Authorization", format!("Bearer {alice_token}")), ("Mcp-Session-Id", session.clone())],
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"jev__jev_check","arguments":{"text":"rm -rf /var/lib/postgresql","condition":"Is this destructive?"}}}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let result = &response["result"];
    assert_eq!(result["content"][0]["type"], "text");
    assert_eq!(result["isError"], false);
    let payload: serde_json::Value =
        serde_json::from_str(result["content"][0]["text"].as_str().expect("tool text"))
            .expect("tool json");
    assert_eq!(payload["result"], true);
    assert_eq!(payload["probability"], 0.9);
    assert_eq!(payload["model"], "jev-1.14.0");

    // Bob cannot reach Alice's namespace, even with a valid token and
    // session of his own: every name resolves strictly within one's own
    // connections.
    let (status, _, bob_session) = initialize(&state, &bob_token).await;
    assert_eq!(status, StatusCode::OK);
    let bob_session = bob_session.expect("bob session");
    let (status, response, _) = post_mcp(
        &state,
        &[("Authorization", format!("Bearer {bob_token}")), ("Mcp-Session-Id", bob_session)],
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"jev__jev_check","arguments":{"text":"x","condition":"y"}}}"#,
    )
    .await;
    assert!(
        status.is_success(),
        "protocol-level success; tool routing fails"
    );
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("unknown tool"),
        "{response}"
    );
}

async fn initialize(
    state: &gateos_server::app_state::AppState,
    token: &str,
) -> (StatusCode, serde_json::Value, Option<String>) {
    post_mcp(
        state,
        &[("Authorization", format!("Bearer {token}")), ("Content-Type", "application/json".to_owned())],
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    )
    .await
}

async fn initialize_and_list(
    state: &gateos_server::app_state::AppState,
    token: &str,
) -> (StatusCode, serde_json::Value, Option<String>) {
    let (status, _, session) = initialize(state, token).await;
    assert_eq!(status, StatusCode::OK);
    let session = session.expect("session id");
    let (status, response, _) = post_mcp(
        state,
        &[
            ("Authorization", format!("Bearer {token}")),
            ("Mcp-Session-Id", session.clone()),
        ],
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    (status, response, Some(session))
}
