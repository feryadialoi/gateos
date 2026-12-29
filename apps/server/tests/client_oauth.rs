//! Downstream client-OAuth integration test — simulates a coding agent:
//! dynamic registration → browser authorization + consent → PKCE token
//! exchange → /mcp calls with the SSO grant → refresh rotation → revocation.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use sha2::Digest;
use tower::ServiceExt;

use gateos_server::platform::db;

use crate::common::{app_state, connection_input, provision_user, test_database_url, unique};

const STUB_PORT: u16 = 19172;
const AGENT_REDIRECT: &str = "http://127.0.0.1:19917/agent/callback";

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

/// Runs an in-process request with optional headers (cookies, bearer).
async fn run(
    state: &gateos_server::app_state::AppState,
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> (
    StatusCode,
    serde_json::Value,
    (Option<String>, Option<String>),
) {
    let app = gateos_server::bootstrap::build_router(state.clone());
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = builder
        .body(Body::from(body.unwrap_or("").to_string()))
        .expect("request");
    let response = app.oneshot(request).await.expect("router response");
    let status = response.status();
    let location = response
        .headers()
        .get(axum::http::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let mcp_session = response
        .headers()
        .get("Mcp-Session-Id")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let headers_out = (location, mcp_session);
    let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .expect("body");
    let json = if bytes.is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::json!(null))
    };
    (status, json, headers_out)
}

fn pkce_pair() -> (String, String) {
    // (verifier, challenge) — standard PKCE S256 derivation.
    let verifier = base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, {
        let mut bytes = [0u8; 32];
        use rand::TryRngCore;
        rand::rngs::OsRng.try_fill_bytes(&mut bytes).expect("rng");
        bytes
    });
    let challenge = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        sha2::Sha256::digest(verifier.as_bytes()),
    );
    (verifier, challenge)
}

#[tokio::test]
async fn coding_agent_oauth_sso_flow() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let _stub = spawn_oauth_stub().await;
    let state = app_state(&db_url).await;
    let tag = unique();
    let user = provision_user(&state.pool, &format!("agent-{tag}@test.local")).await;
    // The user owns a connection to the OAuth-gated stub upstream.
    let connection = state
        .connections
        .create(
            user,
            connection_input(
                "Stub",
                &format!("http://127.0.0.1:{STUB_PORT}/mcp"),
                "oauth",
                None,
            ),
        )
        .await
        .expect("connection");
    let connection_id = uuid::Uuid::parse_str(connection["id"].as_str().unwrap()).unwrap();

    // The user authorizes the provider side (tokens land in the vault).
    let started = state
        .connections
        .start_authorization(user, connection_id)
        .await
        .expect("provider flow");
    let provider_url = started["authorization_url"]
        .as_str()
        .expect("url")
        .to_string();
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let provider_redirect = client
        .get(&provider_url)
        .send()
        .await
        .expect("provider authorize")
        .headers()
        .get(reqwest::header::LOCATION)
        .expect("location")
        .to_str()
        .unwrap()
        .to_string();
    let callback = format!(
        "/auth/provider/callback{}",
        provider_redirect
            .split("/auth/provider/callback")
            .nth(1)
            .unwrap()
    );
    let (status, _, _) = run(&state, "GET", &callback, &[], None).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "provider token exchange");

    // ------------------- now the CODING AGENT's OAuth-SSO path -------------------

    // 1. Dynamic client registration (RFC 7591).
    let (status, response, _) = run(
        &state,
        "POST",
        "/oauth/register",
        &[("Content-Type", "application/json")],
        Some(
            serde_json::json!({
                "client_name": "Feryadi's Coding Agent",
                "redirect_uris": [AGENT_REDIRECT],
                "token_endpoint_auth_method": "none",
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"]
            })
            .to_string()
            .as_str(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{response}");
    let client_id = response["client_id"]
        .as_str()
        .expect("client_id")
        .to_string();

    // 2. The agent opens a browser at the authorization endpoint.
    let (verifier, challenge) = pkce_pair();
    let authorize_url = format!(
        "/auth/client-app/authorize?client_id={}&redirect_uri={}&response_type=code&code_challenge={}&code_challenge_method=S256&state=agent-state-42&scope=mcp",
        url::form_urlencoded::byte_serialize(client_id.as_bytes()).collect::<String>(),
        url::form_urlencoded::byte_serialize(AGENT_REDIRECT.as_bytes()).collect::<String>(),
        challenge
    );
    let (status, body, (location, _)) = run(&state, "GET", &authorize_url, &[], None).await;
    assert_eq!(
        status,
        StatusCode::SEE_OTHER,
        "authorize failed: {body} at {authorize_url}"
    );
    let consent_url = location.expect("consent redirect");
    assert!(consent_url.contains("/consent?authz_id="), "{consent_url}");

    // 3. The user (already SSO-signed-in) views + approves the consent page.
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
    .expect("mint session");

    let authz_id = consent_url
        .split("authz_id=")
        .nth(1)
        .unwrap()
        .trim()
        .to_string();
    let (status, info, _) = run(
        &state,
        "GET",
        &format!("/api/v1/client-apps/{authz_id}"),
        &[("Cookie", &format!("go_session={session}"))],
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "consent info must load with a live session"
    );
    assert_eq!(
        info["client_name"],
        serde_json::Value::String("Feryadi's Coding Agent".into())
    );

    let (status, approval, _) = run(
        &state,
        "POST",
        &format!("/api/v1/client-apps/{authz_id}/approve"),
        &[("Cookie", &format!("go_session={session}"))],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{approval}");
    let agent_redirect = approval["redirect_url"].as_str().expect("redirect_url");
    assert!(
        agent_redirect.starts_with(AGENT_REDIRECT),
        "{agent_redirect}"
    );
    assert!(agent_redirect.contains("state=agent-state-42"));
    let code = agent_redirect
        .split("code=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap();

    // 4. Token exchange with PKCE.
    let (status, tokens, _) = run(
        &state,
        "POST",
        "/oauth/token",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(&format!(
            "grant_type=authorization_code&code={}&client_id={}&redirect_uri={}&code_verifier={}",
            url::form_urlencoded::byte_serialize(code.as_bytes()).collect::<String>(),
            url::form_urlencoded::byte_serialize(client_id.as_bytes()).collect::<String>(),
            url::form_urlencoded::byte_serialize(AGENT_REDIRECT.as_bytes()).collect::<String>(),
            url::form_urlencoded::byte_serialize(verifier.as_bytes()).collect::<String>()
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    let access_token = tokens["access_token"].as_str().expect("access token");
    let refresh_token = tokens["refresh_token"]
        .as_str()
        .expect("refresh token")
        .to_string();
    assert!(access_token.starts_with("gom_"));

    // 5. The agent calls /mcp with its SSO-consented grant — full protocol flow.
    let (status, init, (_, session_header)) = run(
        &state,
        "POST",
        "/mcp",
        &[("Authorization", &format!("Bearer {access_token}"))],
        Some(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{init}");
    let mcp_session = session_header.expect("session");

    let (status, tools, _) = run(
        &state,
        "POST",
        "/mcp",
        &[
            ("Authorization", &format!("Bearer {access_token}")),
            ("Mcp-Session-Id", mcp_session.as_str()),
        ],
        Some(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let tool_names = tools["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(
        tool_names.iter().any(|n| n.starts_with("stub__sum")),
        "agent sees the user's tools; got {tool_names:?}"
    );

    // 6. Tool execution through the grant.
    let (status, result, _) = run(
        &state,
        "POST",
        "/mcp",
        &[("Authorization", &format!("Bearer {access_token}")), ("Mcp-Session-Id", mcp_session.as_str())],
        Some(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"stub__sum","arguments":{"a":7,"b":35}}}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        result["result"]["content"][0]["text"], "42",
        "SSO-granted tool call executed"
    );

    // 7. Refresh rotation: presenting the refresh token invalidates the old access token.
    let (status, rotated, _) = run(
        &state,
        "POST",
        "/oauth/token",
        &[("Content-Type", "application/x-www-form-urlencoded")],
        Some(&format!(
            "grant_type=refresh_token&refresh_token={}&client_id={}",
            url::form_urlencoded::byte_serialize(refresh_token.as_bytes()).collect::<String>(),
            url::form_urlencoded::byte_serialize(client_id.as_bytes()).collect::<String>(),
        )),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rotated}");
    let new_access = rotated["access_token"].as_str().unwrap().to_string();
    assert_ne!(new_access, access_token, "access token must rotate");
    assert_ne!(
        rotated["refresh_token"].as_str().unwrap(),
        refresh_token,
        "refresh token must rotate"
    );

    let (status, _, _) = run(
        &state,
        "POST",
        "/mcp",
        &[("Authorization", &format!("Bearer {access_token}"))],
        Some(r#"{"jsonrpc":"2.0","id":4,"method":"initialize","params":{}}"#),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "old access token must die with rotation"
    );

    // 8. Revocation: the user removes the connected app; the agent is locked out.
    let (status, grant_list, _) = run(
        &state,
        "GET",
        "/api/v1/client-apps",
        &[("Cookie", &format!("go_session={session}"))],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let grants = grant_list["items"].as_array().expect("items");
    assert!(
        grants
            .iter()
            .any(|g| g["client_name"] == "Feryadi's Coding Agent")
    );
    let grant_id = grants
        .iter()
        .find(|g| g["revoked_at"].is_null())
        .map(|g| g["id"].as_str().unwrap())
        .unwrap();

    let (status, _, _) = run(
        &state,
        "DELETE",
        &format!("/api/v1/client-apps/{grant_id}"),
        &[("Cookie", &format!("go_session={session}"))],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _, _) = run(
        &state,
        "POST",
        "/mcp",
        &[("Authorization", &format!("Bearer {new_access}"))],
        Some(r#"{"jsonrpc":"2.0","id":5,"method":"initialize","params":{}}"#),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "revoked grant must stop serving the agent"
    );

    // 9. The unauthenticated challenge points agents at the OAuth metadata.
    let (status, _, _) = run(
        &state,
        "POST",
        "/mcp",
        &[],
        Some(r#"{"jsonrpc":"2.0","id":6,"method":"initialize","params":{}}"#),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn agent_registration_variants_accepted() {
    let Some(db_url) = test_database_url() else {
        eprintln!("skipping: GATEOS_TEST_DATABASE_URL not set");
        return;
    };
    let state = app_state(&db_url).await;

    // 1. RFC 7591 canonical: redirect_uris array — full metadata echoed back.
    let (status, body, _) = run(
        &state,
        "POST",
        "/oauth/register",
        &[("Content-Type", "application/json")],
        Some(
            r#"{"client_name":"Strict Agent","redirect_uris":["http://127.0.0.1:9007/callback"]}"#,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(
        body["redirect_uris"].is_array(),
        "response must include redirect_uris: {body}"
    );
    assert_eq!(body["redirect_uris"][0], "http://127.0.0.1:9007/callback");
    assert!(body["client_id"].as_str().unwrap().starts_with("mcp_"));

    // 2. Lenient: single redirect_uri string.
    let (status, body, _) = run(
        &state,
        "POST",
        "/oauth/register",
        &[("Content-Type", "application/json")],
        Some(r#"{"client_name":"String Agent","redirect_uri":"http://127.0.0.1:9102/cb"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["redirect_uris"][0], "http://127.0.0.1:9102/cb");

    // 3. Lenient: no redirect list at all — loopback-only at authorize time,
    //    and the ephemeral callback port may differ.
    let (status, body, _) = run(
        &state,
        "POST",
        "/oauth/register",
        &[("Content-Type", "application/json")],
        Some(r#"{"client_name":"Loopback Agent"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["redirect_uris"], serde_json::Value::Array(vec![]));
    let client_id = body["client_id"].as_str().unwrap().to_string();

    let (_verifier, challenge) = pkce_pair();
    let authorize_url = format!(
        "/auth/client-app/authorize?client_id={}&redirect_uri={}&response_type=code&code_challenge={}&code_challenge_method=S256&state=lo",
        url::form_urlencoded::byte_serialize(client_id.as_bytes()).collect::<String>(),
        url::form_urlencoded::byte_serialize("http://127.0.0.1:21333/anything".as_bytes())
            .collect::<String>(),
        challenge
    );
    let (status, error_body, (location, _)) = run(&state, "GET", &authorize_url, &[], None).await;
    assert_eq!(
        status,
        StatusCode::SEE_OTHER,
        "loopback variance must be accepted; got {error_body} for {authorize_url}"
    );
    let location = location.expect("location");
    assert!(
        location.contains("/consent?authz_id="),
        "location: {location}"
    );
}
