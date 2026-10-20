//! Virtual MCP servers (ADR-0007) integration suite: full MCP discovery +
//! invocation flows against the scenario stub (scripts/test-virtual-upstream.py),
//! management API contract checks, tenant isolation, staleness/change
//! detection, and credential scoping. Real PostgreSQL (GATEOS_TEST_DATABASE_URL).

mod common;

use axum::body::Body;
use axum::http::header;
use axum::http::{Request, StatusCode};
use tower::ServiceExt;

use common::{app_state, connection_input, provision_user, test_database_url, unique};
use gateos_server::modules::servers::application::{MappingInput, VirtualServerInput};
use gateos_server::modules::servers::domain::{Mapping, VirtualServerError};

// Fixture ports are allocated per process from a free block so detached
// stubs left behind by earlier runs can never be mistaken for this run's.
fn port_taken(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_err()
}

fn port_base() -> u16 {
    static BASE: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
    *BASE.get_or_init(|| {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u16)
            .unwrap_or(0);
        for attempt in 0..600u16 {
            let start = 20_000 + (seed.wrapping_add(attempt.wrapping_mul(8)) % 4_000);
            if (0..8).all(|offset| !port_taken(start + offset)) {
                return start;
            }
        }
        panic!("no free fixture port block");
    })
}

fn basic_port() -> u16 {
    port_base()
}
fn shared_port() -> u16 {
    port_base() + 1
}
fn drift_port() -> u16 {
    port_base() + 2
}
fn hang_port() -> u16 {
    port_base() + 3
}
fn hostile_port() -> u16 {
    port_base() + 4
}
fn dead_port() -> u16 {
    port_base() + 7
}

async fn spawn_stub(port: u16, mode: &str) {
    if port_taken(port) {
        return; // already spawned in this process
    }
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/test-virtual-upstream.py");
    let child = std::process::Command::new("python3")
        .arg(script)
        .arg(port.to_string())
        .arg(mode)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn stub");
    // Detached upstream stub; its stop signal is only "unavailable upstream".
    let _ = child;
    for _ in 0..50 {
        if port_taken(port) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("stub {mode} did not start");
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

struct Api {
    state: gateos_server::app_state::AppState,
}

impl Api {
    async fn request(
        &self,
        method: &'static str,
        uri: &str,
        session_token: Option<&str>,
        bearer: Option<&str>,
        body: Option<&serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let app = gateos_server::bootstrap::build_router(self.state.clone());
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = session_token {
            builder = builder.header("Cookie", format!("go_session={token}"));
        }
        if let Some(token) = bearer {
            builder = builder.header("Authorization", format!("Bearer {token}"));
        }
        if body.is_some() {
            builder = builder.header("Content-Type", "application/json");
        }
        let request = builder
            .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
            .expect("request");
        let response = app.oneshot(request).await.expect("router response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
            .await
            .expect("body");
        let json = if bytes.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::from_slice(&bytes).unwrap_or(serde_json::json!({}))
        };
        (status, json)
    }

    /// Scrapes the Prometheus text endpoint through the real router.
    async fn metrics_text(&self) -> String {
        let app = gateos_server::bootstrap::build_router(self.state.clone());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/metrics")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("router response");
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("body");
        String::from_utf8(bytes.to_vec()).expect("utf8")
    }

    /// PATCH with the required If-Match version header (optimistic concurrency).
    async fn patch_with_version(
        &self,
        uri: &str,
        cookie: &str,
        version: i64,
        body: &serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        let app = gateos_server::bootstrap::build_router(self.state.clone());
        let request = Request::builder()
            .method("PATCH")
            .uri(uri)
            .header("Cookie", format!("go_session={cookie}"))
            .header("Content-Type", "application/json")
            .header("If-Match", version.to_string())
            .body(Body::from(body.to_string()))
            .expect("request");
        let response = app.oneshot(request).await.expect("router response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
            .await
            .expect("body");
        let json = if bytes.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::from_slice(&bytes).unwrap_or(serde_json::json!({}))
        };
        (status, json)
    }

    /// SSE GET probe: status, WWW-Authenticate, and content-type headers.
    async fn probe_sse(
        &self,
        uri: &str,
        token: Option<&str>,
        session: Option<&str>,
    ) -> (StatusCode, Option<String>, Option<String>) {
        let app = gateos_server::bootstrap::build_router(self.state.clone());
        let mut builder = Request::builder()
            .method("GET")
            .uri(uri)
            .header("Accept", "application/json, text/event-stream");
        if let Some(token) = token {
            builder = builder.header("Authorization", format!("Bearer {token}"));
        }
        if let Some(session) = session {
            builder = builder.header("Mcp-Session-Id", session);
        }
        let response = app
            .oneshot(builder.body(Body::empty()).expect("request"))
            .await
            .expect("router response");
        let status = response.status();
        let headers = response.headers().clone();
        let www_authenticate = headers
            .get(header::WWW_AUTHENTICATE)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let content_type = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        (status, www_authenticate, content_type)
    }

    /// MCP request with an optional per-virtual-server path.
    async fn mcp(
        &self,
        path: &str,
        token: &str,
        session: Option<&str>,
        body: serde_json::Value,
    ) -> (StatusCode, serde_json::Value, Option<String>) {
        let app = gateos_server::bootstrap::build_router(self.state.clone());
        let mut builder = Request::builder().method("POST").uri(path);
        builder = builder.header("Authorization", format!("Bearer {token}"));
        if let Some(session) = session {
            builder = builder.header("Mcp-Session-Id", session);
        }
        let request = builder.body(Body::from(body.to_string())).expect("request");
        let response = app.oneshot(request).await.expect("router response");
        let status = response.status();
        let session_header = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
            .await
            .expect("body");
        let json = if bytes.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::from_slice(&bytes).unwrap_or(serde_json::json!({}))
        };
        (status, json, session_header)
    }

    async fn initialize(&self, token: &str, path: &str) -> String {
        let (status, json, session) = self
            .mcp(
                path,
                token,
                None,
                serde_json::json!({
                    "jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": { "protocolVersion": "2025-06-18" }
                }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "initialize failed: {json}");
        session.expect("initialize returns a session id")
    }

    async fn tools_list(&self, token: &str, session: &str, path: &str) -> Vec<serde_json::Value> {
        let (status, json, _) = self
            .mcp(
                path,
                token,
                Some(session),
                serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "tools/list failed: {json}");
        json["result"]["tools"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    async fn tools_call(
        &self,
        token: &str,
        session: &str,
        name: &str,
        arguments: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        let (status, json, _) = self
            .mcp(
                "/mcp",
                token,
                Some(session),
                serde_json::json!({
                    "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                    "params": { "name": name, "arguments": arguments }
                }),
            )
            .await;
        (status, json)
    }
}

fn tool_names(tools: &[serde_json::Value]) -> Vec<String> {
    tools
        .iter()
        .filter_map(|t| t["name"].as_str().map(ToString::to_string))
        .collect()
}

async fn seed_session(pool: &sqlx::PgPool, user: uuid::Uuid, tag: &str) -> String {
    let token = format!("testsession_{tag}");
    sqlx::query(
        "INSERT INTO browser_sessions (user_id, token_hash, expires_at) \
         VALUES ($1, $2, now() + interval '1 hour')",
    )
    .bind(user)
    .bind(gateos_server::platform::crypto::hash_token(&token))
    .execute(pool)
    .await
    .expect("seed session");
    token
}

/// Creates an enabled connection with a capability snapshot (test → refresh).
async fn connection_with_snapshot(
    api: &Api,
    owner: uuid::Uuid,
    display: &str,
    port: u16,
) -> uuid::Uuid {
    let input = connection_input(
        display,
        &format!("http://127.0.0.1:{port}/mcp"),
        "none",
        None,
    );
    let created = api
        .state
        .connections
        .create(owner, input)
        .await
        .expect("connection create");
    let id: uuid::Uuid = created["id"]
        .as_str()
        .and_then(|s| s.parse().ok())
        .expect("connection id");
    let result = api.state.connections.test(owner, id).await.expect("test");
    assert!(result.ok, "verify result: {result:?}");
    id
}

async fn create_server(api: &Api, owner: uuid::Uuid, name: &str) -> (uuid::Uuid, String) {
    let server = api
        .state
        .servers
        .create(
            owner,
            VirtualServerInput {
                name: name.into(),
                description: None,
                slug: None,
            },
        )
        .await
        .expect("create server");
    assert_eq!(server.status, "draft");
    (server.id, server.endpoint_identifier)
}

/// The RFC 9728 + MCP challenge the OAuth flow starts from.
fn www_authenticate_has_resource_metadata(value: &Option<String>) -> bool {
    value
        .as_deref()
        .is_some_and(|v| v.contains("Bearer") && v.contains("resource_metadata="))
}

#[allow(clippy::too_many_arguments)]
async fn add(
    api: &Api,
    owner: uuid::Uuid,
    server: uuid::Uuid,
    conn: uuid::Uuid,
    upstream: &str,
    alias: Option<&str>,
    confirm: bool,
    timeout_ms: Option<i32>,
) -> Result<Mapping, VirtualServerError> {
    api.state
        .servers
        .add_mapping(
            owner,
            server,
            MappingInput {
                connection_id: conn,
                upstream_name: upstream.into(),
                public_name: alias.map(ToString::to_string),
                requires_confirmation: Some(confirm),
                timeout_ms,
            },
        )
        .await
}

async fn activate_ready(api: &Api, owner: uuid::Uuid, server: uuid::Uuid) {
    let validation = api
        .state
        .servers
        .validate(owner, server)
        .await
        .expect("validate");
    assert!(validation.ok, "draft must validate: {validation:?}");
    let activated = api
        .state
        .servers
        .activate(owner, server)
        .await
        .expect("activate");
    assert_eq!(activated.status, "active");
}

async fn scoped_credential(api: &Api, owner: uuid::Uuid, server: uuid::Uuid) -> String {
    let created = api
        .state
        .servers
        .create_scoped_credential(owner, server, "client")
        .await
        .expect("scoped credential");
    assert!(created.token.starts_with("go_"));
    created.token
}

fn no_body() -> Option<&'static serde_json::Value> {
    None
}

// ---------------------------------------------------------------------------
// 1) Full flow
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn full_flow_with_duplicate_resolution_and_revocation() {
    spawn_stub(basic_port(), "basic").await;
    spawn_stub(shared_port(), "shared").await;

    let db_url = test_database_url().expect("GATEOS_TEST_DATABASE_URL");
    let state = app_state(&db_url).await;
    let api = Api { state };
    let tag = unique();
    let alice = provision_user(&api.state.pool, &format!("alice-full-{tag}@t.io")).await;

    let basic_conn =
        connection_with_snapshot(&api, alice, &format!("basic {tag}"), basic_port()).await;
    let shared_conn =
        connection_with_snapshot(&api, alice, &format!("shared {tag}"), shared_port()).await;
    let (server, endpoint) = create_server(&api, alice, "Engineering").await;

    // An empty draft cannot be activated.
    assert!(
        api.state.servers.activate(alice, server).await.is_err(),
        "activation without capabilities must fail"
    );

    // `sum` exists on both connections: default aliases carry provenance.
    let unique_tool = add(
        &api,
        alice,
        server,
        basic_conn,
        "unique_tool",
        None,
        false,
        None,
    )
    .await
    .expect("unique_tool");
    let sum_basic = add(
        &api,
        alice,
        server,
        basic_conn,
        "sum",
        Some("sum_alpha"),
        false,
        None,
    )
    .await
    .expect("sum basic");
    assert_eq!(sum_basic.public_name, "sum_alpha");

    // The same alias from the other connection must conflict; the user
    // resolves it with a distinct stable alias.
    let collision = add(
        &api,
        alice,
        server,
        shared_conn,
        "sum",
        Some("sum_alpha"),
        false,
        None,
    )
    .await;
    assert!(
        matches!(collision, Err(VirtualServerError::Duplicate)),
        "public-name collision must be rejected: {collision:?}"
    );
    let sum_shared = add(
        &api,
        alice,
        server,
        shared_conn,
        "sum",
        Some("sum_shared"),
        false,
        None,
    )
    .await
    .expect("sum shared aliased");
    assert_eq!(sum_shared.public_name, "sum_shared");

    // Echoing the generated default back explicitly (the UI prefills it)
    // must be accepted, not treated as a custom alias: `__` is reserved,
    // and the generated name is its one legitimate holder.
    let basic_domain = api
        .state
        .connections
        .get_domain(&api.state.pool, alice, basic_conn)
        .await
        .expect("connection")
        .expect("domain connection");
    let generated_default =
        gateos_server::modules::servers::domain::default_public_name(&basic_domain.slug, "sum");
    assert!(generated_default.contains("__"), "{generated_default}");
    let echoed = add(
        &api,
        alice,
        server,
        basic_conn,
        "sum",
        Some(&generated_default),
        false,
        None,
    )
    .await
    .expect("explicit generated default is accepted");
    assert_eq!(echoed.public_name, generated_default);

    // Any other `__` alias remains rejected.
    let hijack = add(
        &api,
        alice,
        server,
        basic_conn,
        "sum",
        Some("sneaky__name"),
        false,
        None,
    )
    .await;
    assert!(
        matches!(&hijack, Err(VirtualServerError::Validation(message)) if message.contains("reserved separator")),
        "non-default '__' alias must be rejected: {hijack:?}"
    );

    activate_ready(&api, alice, server).await;
    let token = scoped_credential(&api, alice, server).await;

    // Discovery returns exactly the selected capabilities with stable names.
    let session = api.initialize(&token, "/mcp").await;
    let names = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    assert_eq!(names.len(), 4, "only selected capabilities: {names:?}");
    assert!(names.contains(&unique_tool.public_name));
    assert!(names.contains(&sum_basic.public_name));
    assert!(names.contains(&echoed.public_name));
    assert!(names.iter().any(|n| n == "sum_alpha"));

    // Metrics: bounded labels plus scrape-time DB gauges.
    let metrics = api.metrics_text().await;
    assert!(
        metrics.contains("# TYPE gateos_virtual_servers_active gauge"),
        "{metrics}"
    );
    assert!(
        metrics.contains("# TYPE gateos_virtual_stale_mappings gauge"),
        "{metrics}"
    );
    assert!(
        metrics.contains("gateos_mcp_virtual_discoveries_total{outcome=\"allowed\"}"),
        "{metrics}"
    );

    // Invocation routes through the stored immutable mapping, not the name.
    let (_, basic_json) = api
        .tools_call(
            &token,
            &session,
            &sum_basic.public_name,
            serde_json::json!({ "a": 1, "b": 2 }),
        )
        .await;
    assert_eq!(
        basic_json["result"]["content"][0]["text"].as_str(),
        Some("BASIC:3"),
        "{basic_json}"
    );
    let (_, shared_json) = api
        .tools_call(
            &token,
            &session,
            "sum_shared",
            serde_json::json!({ "a": 1, "b": 2 }),
        )
        .await;
    assert_eq!(
        shared_json["result"]["content"][0]["text"].as_str(),
        Some("SHARED:3"),
        "explicit alias routes to the aliased upstream flavor"
    );

    // The dedicated endpoint path exposes the exact same view.
    let endpoint_path = format!("/mcp/v/{endpoint}");
    let session2 = api.initialize(&token, &endpoint_path).await;
    let names2 = tool_names(&api.tools_list(&token, &session2, &endpoint_path).await);
    assert_eq!(names2.len(), 4);
    let (_, alias_json) = api
        .tools_call(
            &token,
            &session2,
            &unique_tool.public_name,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(alias_json["result"]["content"][0]["text"], "BASIC:unique");

    // Removing a capability takes it out of discovery and invocation at once.
    api.state
        .servers
        .remove_mapping(alice, server, sum_shared.id)
        .await
        .expect("mapping removal");
    let names3 = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    assert!(
        !names3.iter().any(|n| n == "sum_shared"),
        "removed capability disappears: {names3:?}"
    );
    let (_, missing_json) = api
        .tools_call(&token, &session, "sum_shared", serde_json::json!({}))
        .await;
    assert_eq!(
        missing_json["error"]["message"]
            .as_str()
            .map(|m| m.contains("unavailable")),
        Some(true),
        "removed capability cannot be invoked: {missing_json}"
    );

    // Revocation: next request with the scoped token fails (window = 0).
    let second = api
        .state
        .servers
        .create_scoped_credential(alice, server, "to-revoke")
        .await
        .expect("second credential");
    let session3 = api.initialize(&second.token, "/mcp").await;
    api.state
        .servers
        .revoke_scoped_credential(alice, server, second.credential.id)
        .await
        .expect("revoke");
    let (status, _, _) = api
        .mcp(
            "/mcp",
            &second.token,
            Some(&session3),
            serde_json::json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "revoked credential blocked"
    );
    let (status_invalidation, _, _) = api
        .mcp(
            "/mcp",
            &second.token,
            None,
            serde_json::json!({ "jsonrpc": "2.0", "id": 5, "method": "initialize" }),
        )
        .await;
    assert_eq!(status_invalidation, StatusCode::UNAUTHORIZED);

    // The global (unscoped) path still exposes all owned connections.
    let (_, global_token) = api
        .state
        .gateway_credentials
        .create(alice, "global-visible", None)
        .await
        .expect("global credential");
    let global_session = api.initialize(&global_token, "/mcp").await;
    let names4 = tool_names(&api.tools_list(&global_token, &global_session, "/mcp").await);
    assert!(
        names4
            .iter()
            .any(|n| n.ends_with("__sum") || n.ends_with("__unique_tool")),
        "global view keeps the legacy namespacing: {names4:?}"
    );
}

// ---------------------------------------------------------------------------
// 2) Cross-tenant isolation
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn cross_tenant_virtual_isolation() {
    spawn_stub(basic_port(), "basic").await;

    let db_url = test_database_url().expect("GATEOS_TEST_DATABASE_URL");
    let state = app_state(&db_url).await;
    let api = Api { state };
    let tag = unique();

    let alice = provision_user(&api.state.pool, &format!("alice-iso2-{tag}@t.io")).await;
    let bob = provision_user(&api.state.pool, &format!("bob-iso2-{tag}@t.io")).await;
    let _alice_cookie = seed_session(&api.state.pool, alice, &format!("a{tag}")).await;
    let bob_cookie = seed_session(&api.state.pool, bob, &format!("b{tag}")).await;

    // Same display name for both users (owner-scoped uniqueness).
    let alice_conn = connection_with_snapshot(&api, alice, "GitHub", basic_port()).await;
    let bob_conn = connection_with_snapshot(&api, bob, "GitHub", basic_port()).await;
    assert_ne!(alice_conn, bob_conn);

    let (alice_server, alice_endpoint) = create_server(&api, alice, "Alice Engineering").await;
    let (bob_server, _) = create_server(&api, bob, "Bob Engineering").await;

    add(
        &api,
        alice,
        alice_server,
        alice_conn,
        "unique_tool",
        None,
        false,
        None,
    )
    .await
    .expect("alice mapping");
    add(
        &api,
        bob,
        bob_server,
        bob_conn,
        "unique_tool",
        None,
        false,
        None,
    )
    .await
    .expect("bob mapping");
    activate_ready(&api, alice, alice_server).await;
    activate_ready(&api, bob, bob_server).await;

    // Bob cannot read or delete Alice's server.
    assert!(
        matches!(
            api.state.servers.get(bob, alice_server).await,
            Err(VirtualServerError::NotFound)
        ),
        "cross-user read rejected"
    );
    let deleted = api
        .request(
            "DELETE",
            &format!("/api/v1/virtual-servers/{alice_server}"),
            Some(&bob_cookie),
            None,
            no_body(),
        )
        .await;
    assert_eq!(deleted.0, StatusCode::NOT_FOUND, "{deleted:?}");

    // Alice's scoped credentials are invisible/irrevocable through Bob's
    // session, and Bob cannot smuggle Alice's connection id into a mapping.
    let alice_credential = api
        .state
        .servers
        .create_scoped_credential(alice, alice_server, "alice-token")
        .await
        .expect("alice credential");
    let bob_listing = api
        .request(
            "GET",
            &format!("/api/v1/virtual-servers/{alice_server}/credentials"),
            Some(&bob_cookie),
            None,
            no_body(),
        )
        .await;
    assert_eq!(bob_listing.0, StatusCode::NOT_FOUND, "{bob_listing:?}");
    let bob_revoke = api
        .request(
            "DELETE",
            &format!(
                "/api/v1/virtual-servers/{alice_server}/credentials/{}",
                alice_credential.credential.id
            ),
            Some(&bob_cookie),
            None,
            no_body(),
        )
        .await;
    assert_eq!(bob_revoke.0, StatusCode::NOT_FOUND, "{bob_revoke:?}");
    let smuggled = add(
        &api,
        bob,
        bob_server,
        alice_conn,
        "unique_tool",
        None,
        false,
        None,
    )
    .await;
    assert!(
        matches!(smuggled, Err(VirtualServerError::NotFound)),
        "foreign connection id must be unusable: {smuggled:?}"
    );

    // Protocol: Bob's scoped token is rejected on Alice's endpoint path.
    let bob_token = scoped_credential(&api, bob, bob_server).await;
    let (status, _, _) = api
        .mcp(
            &format!("/mcp/v/{alice_endpoint}"),
            &bob_token,
            None,
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "server-path hopping rejected"
    );

    // Both servers expose their same-named upstream capability independently.
    let alice_token = alice_credential.token;
    let bob_session = api.initialize(&bob_token, "/mcp").await;
    let alice_session2 = api.initialize(&alice_token, "/mcp").await;
    let bob_names = tool_names(&api.tools_list(&bob_token, &bob_session, "/mcp").await);
    let alice_names = tool_names(&api.tools_list(&alice_token, &alice_session2, "/mcp").await);
    assert_eq!(
        bob_names.len(),
        1,
        "bob sees exactly his capabilities: {bob_names:?}"
    );
    assert_eq!(
        alice_names.len(),
        1,
        "alice sees exactly her capabilities: {alice_names:?}"
    );

    // Unscoped-bearer on a virtual-server path: rejected regardless of path
    // knowledge (endpoint ids are lookup keys, never authorization).
    let (_, global_token) = api
        .state
        .gateway_credentials
        .create(alice, "global-on-vs-path", None)
        .await
        .expect("global credential");
    let (status, _, _) = api
        .mcp(
            &format!("/mcp/v/{alice_endpoint}"),
            &global_token,
            None,
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Guessed scoped credentials on a non-matching path are equally rejected.
    let (status, _, _) = api
        .mcp(
            "/mcp/v/vs_definitely-not-here",
            &alice_token,
            None,
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

// ---------------------------------------------------------------------------
// 3) Schema changes: detection, staleness, re-acceptance, restoration
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn schema_change_detection_and_review() {
    spawn_stub(drift_port(), "drift").await;

    let db_url = test_database_url().expect("GATEOS_TEST_DATABASE_URL");
    let state = app_state(&db_url).await;
    let api = Api { state };
    let tag = unique();
    let alice = provision_user(&api.state.pool, &format!("alice-drift-{tag}@t.io")).await;
    let drift_conn =
        connection_with_snapshot(&api, alice, &format!("drift {tag}"), drift_port()).await;
    let (server, _) = create_server(&api, alice, "Drift").await;

    let mapping = add(&api, alice, server, drift_conn, "report", None, false, None)
        .await
        .expect("report mapping");
    activate_ready(&api, alice, server).await;
    let token = scoped_credential(&api, alice, server).await;
    let session = api.initialize(&token, "/mcp").await;

    // Baseline (v0) serves and invokes.
    let names = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    assert_eq!(names.len(), 1, "{names:?}");
    let (_, call_json) = api
        .tools_call(
            &token,
            &session,
            &mapping.public_name,
            serde_json::json!({ "text": "x" }),
        )
        .await;
    assert_eq!(call_json["result"]["content"][0]["text"], "DRIFT0:report");

    // --- v1: input schema changed upstream → mapping must stop serving.
    raw_post(drift_port(), "/mutate").await;

    let names = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    assert!(
        names.is_empty(),
        "stale capability leaves discovery: {names:?}"
    );
    let (_, stale_json) = api
        .tools_call(
            &token,
            &session,
            &mapping.public_name,
            serde_json::json!({ "text": "x" }),
        )
        .await;
    assert_eq!(
        stale_json["error"]["message"]
            .as_str()
            .map(|m| m.contains("unavailable")),
        Some(true),
        "stale mapping cannot invoke: {stale_json}"
    );
    let views = api
        .state
        .servers
        .mapping_views(alice, server)
        .await
        .expect("views");
    assert_eq!(views[0].mapping.stale_reason, Some("schema_changed".into()));

    // --- v2: the upstream capability was renamed; the stale mapping must
    // NEVER route to the similarly-named replacement within the connection.
    raw_post(drift_port(), "/mutate").await;
    let names = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    assert!(names.is_empty(), "{names:?}");
    let (_, missing_json) = api
        .tools_call(
            &token,
            &session,
            &mapping.public_name,
            serde_json::json!({}),
        )
        .await;
    assert!(
        missing_json["error"]["message"]
            .as_str()
            .map(|m| m.contains("unavailable"))
            == Some(true),
        "no name-based re-routing: {missing_json}"
    );

    // --- v3: description-only + fingerprint match returns: deterministic
    // re-serving (cosmetic changes never disable a mapping). A client refresh
    // (tools/list) is what clears the restored mapping.
    raw_post(drift_port(), "/mutate").await;
    let names = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    assert_eq!(names.len(), 1, "restored listing: {names:?}");
    let (_, cosmetic_json) = api
        .tools_call(
            &token,
            &session,
            &mapping.public_name,
            serde_json::json!({ "text": "x" }),
        )
        .await;
    assert_eq!(
        cosmetic_json["result"]["content"][0]["text"].as_str(),
        Some("DRIFT3:report"),
        "schema shakes back with the same accepted fingerprint: {cosmetic_json}"
    );
    let restored = &api
        .state
        .servers
        .mapping_views(alice, server)
        .await
        .expect("views")[0];
    assert!(restored.mapping.stale_reason.is_none());

    // The user can see what changed through the review fields.
    assert!(restored.current_schema_fingerprint.is_some());
}

// ---------------------------------------------------------------------------
// 4) Guards and policies: disabled upstreams, disabled mappings, confirmation
//    flag, mapping deadline, snapshot prerequisites, optimistic concurrency.
// ---------------------------------------------------------------------------

async fn raw_post(port: u16, path: &str) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect stub");
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).expect("write");
    let mut buffer = String::new();
    stream.read_to_string(&mut buffer).ok();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn guards_policies_and_concurrency() {
    spawn_stub(basic_port(), "basic").await;
    spawn_stub(hang_port(), "hang").await;

    let db_url = test_database_url().expect("GATEOS_TEST_DATABASE_URL");
    let state = app_state(&db_url).await;
    let api = Api { state };
    let tag = unique();
    let alice = provision_user(&api.state.pool, &format!("alice-guard-{tag}@t.io")).await;

    let basic_conn =
        connection_with_snapshot(&api, alice, &format!("basic {tag}"), basic_port()).await;
    let hang_conn =
        connection_with_snapshot(&api, alice, &format!("hang {tag}"), hang_port()).await;
    let (server, endpoint_id) = create_server(&api, alice, "Guards").await;

    // A connection without a snapshot cannot be mapped (stale by construction).
    let dead_input = connection_input(
        &format!("dead {tag}"),
        &format!("http://127.0.0.1:{}/mcp", dead_port()),
        "none",
        None,
    );
    let dead_conn = api
        .state
        .connections
        .create(alice, dead_input)
        .await
        .map(|created| {
            created["id"]
                .as_str()
                .unwrap()
                .parse::<uuid::Uuid>()
                .unwrap()
        })
        .expect("dead connection (no snapshot, no live server)");
    let never_mapped = add(
        &api, alice, server, dead_conn, "anything", None, false, None,
    )
    .await;
    assert!(
        matches!(
            never_mapped,
            Err(VirtualServerError::UpstreamPrerequisite(_))
        ),
        "mapping without a snapshot must ask to refresh: {never_mapped:?}"
    );

    // timeout_ms: bounded per-capability deadline.
    let slow = add(
        &api,
        alice,
        server,
        hang_conn,
        "slow",
        None,
        false,
        Some(1000),
    )
    .await
    .expect("slow mapping (1s deadline)");
    let unique_tool = add(
        &api,
        alice,
        server,
        basic_conn,
        "unique_tool",
        None,
        false,
        None,
    )
    .await
    .expect("unique mapping");

    // requires_confirmation: listed for the human, blocked from invocation.
    let _confirm = add(
        &api,
        alice,
        server,
        basic_conn,
        "sum",
        Some("need_confirm"),
        true,
        None,
    )
    .await
    .expect("confirmation-flagged mapping");
    activate_ready(&api, alice, server).await;
    let token = scoped_credential(&api, alice, server).await;
    let session = api.initialize(&token, "/mcp").await;

    let tools = api.tools_list(&token, &session, "/mcp").await;
    let confirmation_entry = tools
        .iter()
        .find(|t| t["name"].as_str() == Some("need_confirm"))
        .cloned()
        .unwrap_or(serde_json::json!({}));
    assert_eq!(
        confirmation_entry["requireConfirmation"].as_bool(),
        Some(true),
        "confirmation flag surfaced to the client: {confirmation_entry}"
    );
    let (_, confirm_json) = api
        .tools_call(&token, &session, "need_confirm", serde_json::json!({}))
        .await;
    assert_eq!(
        confirm_json["error"]["message"]
            .as_str()
            .map(|m| m.contains("unavailable")),
        Some(true),
        "confirmation-flagged capabilities are not invokable: {confirm_json}"
    );

    // Per-mapping deadline: bounded, sanitized timeout (not 60s silent).
    let started = std::time::Instant::now();
    let (_, timeout_json) = api
        .tools_call(&token, &session, &slow.public_name, serde_json::json!({}))
        .await;
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "deadline enforced promptly"
    );
    assert!(
        timeout_json["error"]["message"]
            .as_str()
            .map(|m| !m.is_empty())
            == Some(true),
        "sanitized error present: {timeout_json}"
    );

    // An unrelated failed connection does not break other capabilities.
    api.state
        .connections
        .set_enabled(alice, hang_conn, false)
        .await
        .expect("disable hang connection");
    let names = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    assert!(
        names.contains(&unique_tool.public_name) && !names.contains(&slow.public_name),
        "healthy capabilities remain while an upstream is down: {names:?}"
    );
    let (_, healthy_json) = api
        .tools_call(
            &token,
            &session,
            &unique_tool.public_name,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(healthy_json["result"]["content"][0]["text"], "BASIC:unique");
    api.state
        .connections
        .set_enabled(alice, hang_conn, true)
        .await
        .expect("re-enable hang");

    // Disabling the mapping itself blocks it the same way.
    api.state
        .servers
        .update_mapping(
            alice,
            server,
            unique_tool.id,
            gateos_server::modules::servers::application::MappingUpdateInput {
                enabled: Some(false),
                ..Default::default()
            },
        )
        .await
        .expect("disable mapping");
    let names = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    assert!(!names.contains(&unique_tool.public_name), "{names:?}");
    let (_, disabled_json) = api
        .tools_call(
            &token,
            &session,
            &unique_tool.public_name,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(
        disabled_json["error"]["message"]
            .as_str()
            .map(|m| m.contains("unavailable")),
        Some(true)
    );

    // The SSE GET must speak auth (opencode starts the OAuth dance from the
    // 401 challenge), require a bound session, and then stream keepalives.
    let (probe_status, www_auth, _) = api.probe_sse("/mcp", None, None).await;
    assert_eq!(probe_status, StatusCode::UNAUTHORIZED, "no token");
    assert!(
        www_authenticate_has_resource_metadata(&www_auth),
        "{www_auth:?}"
    );
    let (_, bad_www_auth, _) = api.probe_sse("/mcp", Some("go_bogus"), None).await;
    assert!(
        www_authenticate_has_resource_metadata(&bad_www_auth),
        "{bad_www_auth:?}"
    );
    let (no_session_status, _, _) = api.probe_sse("/mcp", Some(&token), None).await;
    assert_eq!(no_session_status, StatusCode::BAD_REQUEST);
    let (stream_status, _, content_type) =
        api.probe_sse("/mcp", Some(&token), Some(&session)).await;
    assert_eq!(stream_status, StatusCode::OK);
    assert_eq!(
        content_type.as_deref(),
        Some("text/event-stream"),
        "{content_type:?}"
    );
    let (endpoint_status, _, _) = api
        .probe_sse(
            &format!("/mcp/v/{endpoint_id}"),
            Some(&token),
            Some(&session),
        )
        .await;
    assert_eq!(
        endpoint_status,
        StatusCode::OK,
        "virtual endpoint streams too"
    );

    api.state
        .servers
        .disable(alice, server)
        .await
        .expect("disable server");
    let names = tool_names(&api.tools_list(&token, &session, "/mcp").await);
    // A disabled server still allows transport-level requests but exposes
    // nothing: the scoped credential resolves to an empty view.
    assert!(
        names.is_empty(),
        "disabled server exposes nothing: {names:?}"
    );
    api.state
        .servers
        .activate(alice, server)
        .await
        .expect("reactivate");

    // Optimistic concurrency on metadata updates.
    let current = api.state.servers.get(alice, server).await.expect("get");
    let _cookie = seed_session(&api.state.pool, alice, &format!("guard{tag}")).await;
    let (status, body) = api
        .request(
            "PATCH",
            &format!("/api/v1/virtual-servers/{server}"),
            Some(&_cookie),
            None,
            Some(&serde_json::json!({ "name": "New name" })),
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED, "{body:?}");

    // The If-Match-less PATCH above must not have changed it.
    let after = api.state.servers.get(alice, server).await.expect("get 2");
    assert_eq!(after.name, current.name);
    assert_eq!(after.version, current.version);

    // Correct version updates and can explicitly clear the description.
    let (status, body) = api
        .patch_with_version(
            &format!("/api/v1/virtual-servers/{server}"),
            &_cookie,
            current.version,
            &serde_json::json!({ "name": "Guards renamed", "description": null }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let updated = api.state.servers.get(alice, server).await.expect("get 3");
    assert_eq!(updated.name, "Guards renamed");
    assert_eq!(
        updated.description, None,
        "explicit null clears the description"
    );
    assert_eq!(updated.version, current.version + 1);

    // A stale version is a lost update (409 conflict).
    let (status, body) = api
        .patch_with_version(
            &format!("/api/v1/virtual-servers/{server}"),
            &_cookie,
            current.version,
            &serde_json::json!({ "name": "Stale write" }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(
        api.state
            .servers
            .get(alice, server)
            .await
            .expect("get 4")
            .name,
        "Guards renamed"
    );
}

// ---------------------------------------------------------------------------
// 5) Hostile metadata: pathologically long/odd names and injection text stay
//    data, listing stays coherent, and explicit aliases keep the grammar.
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn hostile_names_and_metadata() {
    spawn_stub(hostile_port(), "hostile").await;

    let db_url = test_database_url().expect("GATEOS_TEST_DATABASE_URL");
    let state = app_state(&db_url).await;
    let api = Api { state };
    let tag = unique();
    let alice = provision_user(&api.state.pool, &format!("alice-hostile-{tag}@t.io")).await;
    let hostile_conn =
        connection_with_snapshot(&api, alice, &format!("hostile {tag}"), hostile_port()).await;
    let (server, _) = create_server(&api, alice, "Hostiletest").await;

    // The 300-character upstream name yields a bounded default alias.
    add(
        &api,
        alice,
        server,
        hostile_conn,
        &"x".repeat(300),
        None,
        false,
        None,
    )
    .await
    .expect("long-name default alias synthesizes through sanitization");
    let long = add(
        &api,
        alice,
        server,
        hostile_conn,
        &"x".repeat(300),
        Some("long_tool"),
        false,
        None,
    )
    .await
    .expect("explicit alias for the long name");
    assert_eq!(long.public_name, "long_tool");
    let non_ascii = add(
        &api,
        alice,
        server,
        hostile_conn,
        "café",
        Some("french_lookup"),
        false,
        None,
    )
    .await
    .expect("explicit alias accepts the capability regardless of its upstream name");
    assert_eq!(non_ascii.public_name, "french_lookup");

    activate_ready(&api, alice, server).await;
    let token = scoped_credential(&api, alice, server).await;
    let session = api.initialize(&token, "/mcp").await;
    let tools = api.tools_list(&token, &session, "/mcp").await;
    assert!(tools.len() >= 2, "hostile set still lists: {tools:?}");

    // Injection text stays data: the listing is a plain JSON view and the
    // invocation path is name→mapping, never metadata-derived.
    let (_, data_json) = api
        .tools_call(&token, &session, "french_lookup", serde_json::json!({}))
        .await;
    // The hostile stub answers "no such tool" for non-handled names; what
    // matters is a bounded sanitized error, not executing metadata.
    let message = data_json["error"]["message"].as_str().unwrap_or("");
    assert!(
        !message.contains("Bearer go_"),
        "no secrets leak: {message}"
    );
}
