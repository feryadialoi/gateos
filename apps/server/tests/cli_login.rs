//! CLI (TUI) loopback login (ADR-0008): browser approval → loopback redirect →
//! PKCE code exchange → Bearer session on the management API → logout.

// Shared helpers; this suite uses only some of them.
#[allow(dead_code)]
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use tower::ServiceExt;

use common::{app_state, provision_user, test_database_url, unique};
use gateos_server::modules::identity::application::pkce_s256;

struct Reply {
    status: StatusCode,
    location: Option<String>,
    body: String,
}

async fn run(
    state: &gateos_server::app_state::AppState,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Reply {
    let app = gateos_server::bootstrap::build_router(state.clone());
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = app
        .oneshot(builder.body(Body::from(body.to_string())).expect("request"))
        .await
        .expect("router response");
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("body");
    Reply {
        status,
        location,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

/// A signed-in browser: a session row created directly (not the OIDC path).
async fn browser_session(state: &gateos_server::app_state::AppState, email: &str) -> String {
    let user_id = provision_user(&state.pool, email).await;
    let token = gateos_server::platform::crypto::generate_token("");
    gateos_server::modules::identity::infrastructure::create_session(
        &state.pool,
        user_id,
        &gateos_server::platform::crypto::hash_token(&token),
        Some("test-browser"),
        std::time::Duration::from_secs(3600),
    )
    .await
    .expect("session");
    format!("go_session={token}")
}

const VERIFIER: &str = "verifier-0123456789-abcdefghijklmnopqrstuvwxyz-ABCDEFG";
const STATE: &str = "state_0123456789abcdef";

fn form(port: u16, challenge: &str, state: &str) -> String {
    format!("port={port}&code_challenge={challenge}&state={state}")
}

/// Approves in the browser and returns the one-time code from the loopback redirect.
async fn approve(
    state: &gateos_server::app_state::AppState,
    cookie: &str,
    challenge: &str,
) -> String {
    let reply = run(
        state,
        "POST",
        "/auth/cli/authorize",
        &[
            ("cookie", cookie),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
        &form(18765, challenge, STATE),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let location = url::Url::parse(&reply.location.expect("location")).expect("url");
    assert_eq!(location.host_str(), Some("127.0.0.1"));
    assert_eq!(location.port(), Some(18765));
    assert_eq!(location.path(), "/callback");
    let pairs: std::collections::HashMap<_, _> = location.query_pairs().into_owned().collect();
    assert_eq!(pairs.get("state").map(String::as_str), Some(STATE));
    pairs.get("code").expect("code").clone()
}

async fn exchange(state: &gateos_server::app_state::AppState, code: &str, verifier: &str) -> Reply {
    run(
        state,
        "POST",
        "/auth/cli/token",
        &[
            ("content-type", "application/json"),
            ("user-agent", "gateos-tui/test"),
        ],
        &serde_json::json!({ "code": code, "code_verifier": verifier }).to_string(),
    )
    .await
}

#[tokio::test]
async fn cli_login_full_flow() {
    let Some(url) = test_database_url() else {
        return;
    };
    let state = app_state(&url).await;
    let cookie = browser_session(&state, &format!("cli-{}@example.com", unique())).await;
    let challenge = pkce_s256(VERIFIER);
    let query = format!("/auth/cli/authorize?{}", form(18765, &challenge, STATE));

    // Signed out: bounce through Google sign-in with this page as `next`.
    let reply = run(&state, "GET", &query, &[], "").await;
    assert!(reply.status.is_redirection());
    let location = reply.location.expect("location");
    assert!(
        location.starts_with("/auth/google/login?next="),
        "{location}"
    );
    let next = url::Url::parse(&format!("http://x{location}"))
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "next")
        .map(|(_, v)| v.into_owned())
        .unwrap();
    assert_eq!(next, query);

    // Signed in: confirmation page, values echoed into the form.
    let reply = run(&state, "GET", &query, &[("cookie", &cookie)], "").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.contains("Authorize TUI"));
    assert!(reply.body.contains(&challenge));

    // Approve → code; exchange with the right verifier → session token.
    let code = approve(&state, &cookie, &challenge).await;
    let reply = exchange(&state, &code, VERIFIER).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let body: serde_json::Value = serde_json::from_str(&reply.body).unwrap();
    let token = body["session_token"].as_str().unwrap().to_string();
    assert!(body["expires_at"].is_string());

    // The token works as Bearer on the management API.
    let bearer = format!("Bearer {token}");
    let me = run(
        &state,
        "GET",
        "/api/v1/me",
        &[("authorization", &bearer)],
        "",
    )
    .await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);

    // Single use: the same code cannot be exchanged twice.
    let again = exchange(&state, &code, VERIFIER).await;
    assert_eq!(again.status, StatusCode::UNAUTHORIZED);

    // Logout with the Bearer token revokes that session.
    let out = run(
        &state,
        "POST",
        "/auth/logout",
        &[("authorization", &bearer)],
        "",
    )
    .await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    let me = run(
        &state,
        "GET",
        "/api/v1/me",
        &[("authorization", &bearer)],
        "",
    )
    .await;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn cli_login_rejects_bad_requests() {
    let Some(url) = test_database_url() else {
        return;
    };
    let state = app_state(&url).await;
    let cookie = browser_session(&state, &format!("cli-{}@example.com", unique())).await;
    let challenge = pkce_s256(VERIFIER);

    // Wrong verifier: rejected, and the code is consumed anyway.
    let code = approve(&state, &cookie, &challenge).await;
    let wrong = "wrong-verifier-0123456789-abcdefghijklmnopqrstuvwxyz";
    assert_eq!(
        exchange(&state, &code, wrong).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        exchange(&state, &code, VERIFIER).await.status,
        StatusCode::UNAUTHORIZED
    );

    // Unknown code.
    assert_eq!(
        exchange(&state, "nope", VERIFIER).await.status,
        StatusCode::UNAUTHORIZED
    );

    // Approval without a session cookie (e.g. a cross-site forged POST).
    let reply = run(
        &state,
        "POST",
        "/auth/cli/authorize",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(18765, &challenge, STATE),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

    // Malformed parameters: privileged port, bad challenge, short state.
    for bad in [
        form(80, &challenge, STATE),
        form(18765, "short", STATE),
        form(18765, &challenge, "x"),
    ] {
        let page = run(
            &state,
            "GET",
            &format!("/auth/cli/authorize?{bad}"),
            &[("cookie", &cookie)],
            "",
        )
        .await;
        assert_eq!(page.status, StatusCode::BAD_REQUEST, "{bad}");
    }

    // A gateway credential is not a management session.
    let gw = run(
        &state,
        "GET",
        "/api/v1/me",
        &[("authorization", "Bearer go_notasessiontoken")],
        "",
    )
    .await;
    assert_eq!(gw.status, StatusCode::UNAUTHORIZED);
}
