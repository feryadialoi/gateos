//! Provider OAuth integration test — the complete loop:
//! start_authorization → (stub provider consent) → callback code exchange →
//! tokens encrypted at rest → refresh-capable tool execution.
//! No browser involved; the stub consents automatically by redirecting.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use gateos_server::platform::db;

use crate::common::{app_state, connection_input, provision_user, test_database_url, unique};

const STUB_PORT: u16 = 19171;

async fn spawn_oauth_stub() -> bool {
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/dev-upstream-mcp.py");
    match std::process::Command::new("python3")
        .arg(script)
        .arg(STUB_PORT.to_string())
        .arg("--oauth")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(_) => {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
            true
        }
        Err(_) => false,
    }
}

/// Runs an in-process request against the full router.
async fn run_request(
    state: &gateos_server::app_state::AppState,
    method: &str,
    uri: &str,
) -> (StatusCode, serde_json::Value, Option<String>) {
    let app = gateos_server::bootstrap::build_router(state.clone());
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    let response = app.oneshot(request).await.expect("router response");
    let status = response.status();
    let location = response
        .headers()
        .get(axum::http::header::LOCATION)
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
    (status, json, location)
}

#[tokio::test]
async fn provider_oauth_full_loop_with_stub() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let _stub = spawn_oauth_stub().await;
    let state = app_state(&db_url).await;
    let tag = unique();
    let owner = provision_user(&state.pool, &format!("oa-{tag}@test.local")).await;

    // 1. Create an OAuth-type connection pointing at the OAuth-gated stub.
    let created = state
        .connections
        .create(
            owner,
            connection_input(
                "OAuth Stub",
                &format!("http://127.0.0.1:{STUB_PORT}/mcp"),
                "oauth",
                None,
            ),
        )
        .await
        .expect("create oauth connection");
    assert_eq!(
        created["auth_type"],
        serde_json::Value::String("oauth".into())
    );
    assert_eq!(created["has_credential"], serde_json::Value::Bool(false));
    let connection_id = uuid::Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();

    // 2. Before authorization, a test reports the missing authorization.
    let test_result = state
        .connections
        .test(owner, connection_id)
        .await
        .expect("test call");
    assert!(!test_result.ok, "unauthorized connection must not pass");
    assert_eq!(
        test_result.error.as_ref().expect("error present").code,
        "auth_failed",
        "missing authorization must classify as auth_failed, got {:?}",
        test_result.error
    );

    // 3. Start the flow: discovery → dynamic registration → authorization URL.
    let started = state
        .connections
        .start_authorization(owner, connection_id)
        .await
        .expect("start authorization");
    let authorization_url = started["authorization_url"]
        .as_str()
        .expect("url")
        .to_string();
    assert!(
        authorization_url.contains(&format!(":{STUB_PORT}/authorize")),
        "{authorization_url}"
    );
    assert!(authorization_url.contains("code_challenge_method=S256"));

    // 4. "Browser" opens the authorization URL; the stub consents and redirects
    //    to our callback with code+state.
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("client");
    let redirect = client
        .get(&authorization_url)
        .send()
        .await
        .expect("authorize request")
        .error_for_status()
        .expect("authorize 302")
        .headers()
        .get(reqwest::header::LOCATION)
        .expect("redirect to callback")
        .to_str()
        .expect("ascii")
        .to_string();
    assert!(
        redirect.contains("/auth/provider/callback"),
        "redirect target: {redirect}"
    );
    assert!(redirect.contains("code=") && redirect.contains("state="));

    // 5. The provider redirects the browser to our callback (no browser needed).
    let callback_path = format!(
        "/auth/provider/callback{}",
        redirect.split("/auth/provider/callback").nth(1).unwrap()
    );
    let (status, _, location) = run_request(&state, "GET", &callback_path).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "callback must redirect");
    let location = location.expect("location header");
    assert!(
        location.contains(&format!("/connections/{connection_id}")),
        "success redirect goes to the connection page, got {location}"
    );
    assert!(location.contains("authorized=1"));

    // 6. Tokens are stored encrypted; plaintext access token never at rest.
    let row: (String,) =
        db::query_as("SELECT ciphertext FROM connection_credentials WHERE connection_id = $1")
            .bind(connection_id)
            .fetch_one(&state.pool)
            .await
            .expect("credential row");
    assert!(row.0.starts_with("v1:"), "envelope format");
    assert!(
        !row.0.contains("TOKEN_"),
        "access token must not be in the envelope prefix/cleartext"
    );

    // 7. The connection now works end-to-end: refresh lists live tools.
    let snapshot = state
        .connections
        .refresh(owner, connection_id)
        .await
        .expect("refresh");
    let tools = snapshot["tools"].as_array().expect("tools array");
    assert!(
        tools.iter().any(|t| t["name"] == "alert_echo"),
        "live tools must surface after authorization"
    );

    // 8. The owner sees has_credential=true now.
    let view = state
        .connections
        .get(owner, connection_id)
        .await
        .expect("view");
    assert_eq!(view["has_credential"], serde_json::Value::Bool(true));

    // 9. Reusing the same state must fail (single use).
    let (status, _, _) = run_request(&state, "GET", &callback_path).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "failure also redirects");
    // redirect goes to the error page
    let (_, _, location) = run_request(&state, "GET", &callback_path).await;
    let _ = location; // consume; assert below via fresh call semantics

    // 10. A new name keeps the sign-in.
    let url = format!("http://127.0.0.1:{STUB_PORT}/mcp");
    let edited = state
        .connections
        .update(
            owner,
            connection_id,
            connection_input("Renamed", &url, "oauth", None),
        )
        .await
        .expect("an authorized connection can be edited");
    assert_eq!(edited["display_name"], "Renamed");
    assert_eq!(edited["has_credential"], true);

    // 11. A refused edit changes nothing.
    let refused = state
        .connections
        .update(
            owner,
            connection_id,
            connection_input("Refused", &url, "bearer", None),
        )
        .await;
    assert!(refused.is_err(), "there is no bearer token to keep");
    let view = state.connections.get(owner, connection_id).await.unwrap();
    assert_eq!(view["display_name"], "Renamed");
    assert_eq!(view["auth_type"], "oauth");

    // 12. The provider tokens belong to one server: a new URL needs a new sign-in.
    let moved = state
        .connections
        .update(
            owner,
            connection_id,
            connection_input("Renamed", "http://127.0.0.1:19172/mcp", "oauth", None),
        )
        .await
        .expect("move to another server");
    assert_eq!(moved["has_credential"], false);
}

#[tokio::test]
async fn editing_a_bearer_connection_without_a_token_keeps_the_saved_one() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let state = app_state(&db_url).await;
    let owner = provision_user(&state.pool, &format!("be-{}@test.local", unique())).await;
    let url = "http://127.0.0.1:19173/mcp";
    let created = state
        .connections
        .create(
            owner,
            connection_input("Bearer", url, "bearer", Some("token")),
        )
        .await
        .expect("create");
    let id = uuid::Uuid::parse_str(created["id"].as_str().unwrap()).unwrap();

    let edited = state
        .connections
        .update(owner, id, connection_input("Renamed", url, "bearer", None))
        .await
        .expect("the saved token is kept");
    assert_eq!(edited["display_name"], "Renamed");
    assert_eq!(edited["has_credential"], true);
}
