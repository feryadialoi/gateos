//! Standalone mode (specs/standalone-mode.md), against a real server on a free port
//! with its data in a folder of its own.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use gateos_server::standalone::{Error, Options, Server};
use reqwest::header::{HOST, ORIGIN};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::connection_input;

struct Running {
    url: String,
    state: gateos_server::app_state::AppState,
    stop: tokio::sync::oneshot::Sender<()>,
    server: tokio::task::JoinHandle<Result<(), Error>>,
}

impl Running {
    async fn start(data_dir: &Path) -> Self {
        let server = Server::start(options(data_dir)).await.expect("start");
        let (url, state) = (server.url().to_string(), server.state.clone());
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(server.run(async {
            let _ = stopped.await;
        }));
        Self {
            url,
            state,
            stop,
            server,
        }
    }

    async fn stop(self) {
        self.stop.send(()).expect("still running");
        self.server.await.expect("no panic").expect("clean stop");
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
            .request(method, format!("{}{path}", self.url))
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        self.request(Method::GET, path).send().await.expect(path)
    }

    async fn me(&self) -> Value {
        self.get("/api/v1/me").await.json().await.expect("me")
    }

    /// One JSON-RPC call without any token.
    async fn mcp(&self, session: Option<&str>, method: &str, params: Value) -> reqwest::Response {
        let mut request = self
            .request(Method::POST, "/mcp")
            .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }));
        if let Some(session) = session {
            request = request.header("Mcp-Session-Id", session);
        }
        request.send().await.expect(method)
    }

    async fn mcp_session(&self) -> String {
        let response = self
            .mcp(
                None,
                "initialize",
                json!({ "protocolVersion": "2025-06-18" }),
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        response.headers()["mcp-session-id"]
            .to_str()
            .unwrap()
            .to_string()
    }
}

fn options(data_dir: &Path) -> Options {
    Options {
        port: 0,
        data_dir: data_dir.to_path_buf(),
    }
}

/// A path in the build folder that does not exist yet.
fn new_folder() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("standalone-{}", uuid::Uuid::new_v4()))
}

/// The upstream MCP server of the tests; ends with the test.
struct Upstream(Child, u16);

impl Upstream {
    async fn start() -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("a free port")
            .port();
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/dev-upstream-mcp.py");
        let child = Command::new("python3")
            .arg(script)
            .arg(port.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("python3");
        let upstream = Self(child, port);
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
            {
                return upstream;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("the upstream did not start");
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.1)
    }
}

impl Drop for Upstream {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// spec: standalone-mode.AC-001
#[tokio::test]
async fn the_api_needs_no_sign_in_and_keeps_its_user() {
    let folder = new_folder();
    let app = Running::start(&folder).await;
    let first = app.me().await;
    assert_eq!(first["standalone"], true);
    assert_eq!(first["display_name"], "Local user");
    app.stop().await;

    let app = Running::start(&folder).await;
    assert_eq!(app.me().await["id"], first["id"]);
    app.stop().await;
}

// spec: standalone-mode.AC-004
// spec: standalone-mode.AC-005
#[tokio::test]
async fn mcp_needs_no_token_but_refuses_a_wrong_one() {
    let upstream = Upstream::start().await;
    let app = Running::start(&new_folder()).await;
    let created = app
        .request(Method::POST, "/api/v1/connections")
        .json(&json!({ "display_name": "Stub", "server_url": upstream.url(), "auth_type": "none" }))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);

    let session = app.mcp_session().await;
    let list: Value = app
        .mcp(Some(&session), "tools/list", json!({}))
        .await
        .json()
        .await
        .unwrap();
    let names = list["result"]["tools"].as_array().unwrap();
    assert!(names.iter().any(|t| t["name"] == "stub__sum"), "{list}");

    let call = json!({ "name": "stub__sum", "arguments": { "a": 40, "b": 2 } });
    let answer: Value = app
        .mcp(Some(&session), "tools/call", call)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(answer["result"]["content"][0]["text"], "42", "{answer}");

    // The hosted server stops a token after 60 calls in a minute.
    for _ in 0..70 {
        let ping = app.mcp(Some(&session), "ping", json!({})).await;
        assert_eq!(ping.status(), StatusCode::OK);
    }

    for token in ["go_unknown", "gom_unknown"] {
        let refused = app
            .request(Method::POST, "/mcp")
            .bearer_auth(token)
            .json(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }))
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), StatusCode::UNAUTHORIZED, "{token}");
    }
    app.stop().await;
}

// spec: standalone-mode.AC-006
#[tokio::test]
async fn websites_cannot_reach_it() {
    let app = Running::start(&new_folder()).await;
    for path in ["/mcp", "/api/v1/connections", "/dashboard", "/healthz"] {
        for (name, value) in [
            (HOST, "evil.example"),
            (ORIGIN, "https://evil.example"),
            (ORIGIN, "null"),
        ] {
            let response = app
                .request(Method::POST, path)
                .header(&name, value)
                .body("{}")
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path} {value}");
        }
    }
    let own_page = app
        .request(Method::GET, "/api/v1/me")
        .header(ORIGIN, &app.url)
        .send()
        .await
        .unwrap();
    assert_eq!(own_page.status(), StatusCode::OK);
    app.stop().await;
}

// spec: standalone-mode.AC-007
#[tokio::test]
async fn it_listens_on_this_computer_only() {
    let app = Running::start(&new_folder()).await;
    let port = url::Url::parse(&app.url).unwrap().port().unwrap();
    assert_eq!(app.state.config.bind_addr, format!("127.0.0.1:{port}"));
    let taken = Server::start(Options {
        port,
        data_dir: new_folder(),
    })
    .await;
    assert!(matches!(taken.err(), Some(Error::PortInUse(p)) if p == port));
    app.stop().await;
}

// spec: standalone-mode.AC-008
#[tokio::test]
async fn data_and_saved_credentials_survive_a_restart() {
    let folder = new_folder();
    let app = Running::start(&folder).await;
    let user = app.state.local_user().unwrap().user_id;
    let input = connection_input("Secret", "http://127.0.0.1:1/mcp", "bearer", Some("s3cret"));
    let created = app.state.connections.create(user, input).await.unwrap();
    let id = created["id"].as_str().unwrap().parse().unwrap();
    app.stop().await;

    let app = Running::start(&folder).await;
    let connection = app
        .state
        .connections
        .get_domain(&app.state.pool, user, id)
        .await
        .unwrap()
        .expect("the connection is still there");
    let bearer = app.state.connections.upstream_bearer(&connection).await;
    assert_eq!(bearer.unwrap().as_deref(), Some("s3cret"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&folder), 0o700);
        let mut files = 0;
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            assert_eq!(mode(&path), 0o600, "{}", path.display());
            files += 1;
        }
        assert!(files >= 2, "the database and the key");
    }
    app.stop().await;
}

// spec: standalone-mode.AC-009
#[tokio::test]
async fn a_missing_key_stops_the_start() {
    let folder = new_folder();
    Running::start(&folder).await.stop().await;
    let key = folder.join("encryption.key");
    std::fs::remove_file(&key).unwrap();

    let error = Server::start(options(&folder)).await.err().expect("no key");
    assert!(error.to_string().contains(key.to_str().unwrap()), "{error}");
    assert!(!key.exists(), "no new key is made");
}

// spec: standalone-mode.AC-010
#[tokio::test]
async fn activity_pages_hold_every_event_once() {
    let app = Running::start(&new_folder()).await;
    let user = app.state.local_user().unwrap().user_id;
    for n in 0..250 {
        let detail = json!({ "n": n });
        gateos_server::modules::audit::record(
            &app.state.pool,
            Some(user),
            "test",
            None,
            None,
            detail,
        )
        .await;
    }
    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let query = cursor.map(|c: String| ("cursor", c));
        let page: Value = app
            .request(Method::GET, "/api/v1/activity?limit=40")
            .query(&query.into_iter().collect::<Vec<_>>())
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        for event in page["items"].as_array().unwrap() {
            seen.push(event["detail"]["n"].as_i64().unwrap());
        }
        match page["next_cursor"].as_str() {
            Some(next) => cursor = Some(next.to_string()),
            None => break,
        }
    }
    assert_eq!(seen, (0..250).rev().collect::<Vec<_>>());
    app.stop().await;
}

// spec: standalone-mode.AC-011
#[tokio::test]
async fn it_serves_the_web_ui() {
    let app = Running::start(&new_folder()).await;
    let root = app.get("/").await;
    assert_eq!(root.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(root.headers()["location"], "/dashboard");
    assert_eq!(
        app.get("/api/v1/nothing").await.status(),
        StatusCode::NOT_FOUND
    );

    let exported = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/out/dashboard.html");
    if !exported.exists() {
        eprintln!("skipping the pages: the web UI is not exported (make standalone-build)");
        app.stop().await;
        return;
    }
    let connection = format!("/connections/{}", uuid::Uuid::new_v4());
    for path in [
        "/dashboard",
        "/connections",
        &connection,
        "/connections/new",
    ] {
        let page = app.get(path).await;
        assert_eq!(page.status(), StatusCode::OK, "{path}");
        assert_eq!(page.headers()["content-type"], "text/html", "{path}");
        let head = app.request(Method::HEAD, path).send().await.unwrap();
        assert_eq!(head.status(), StatusCode::OK, "HEAD {path}");
    }
    assert_eq!(app.get("/nothing").await.status(), StatusCode::NOT_FOUND);
    app.stop().await;
}

/// An MCP client keeps a stream open for as long as it runs.
#[tokio::test]
async fn an_open_stream_does_not_hold_up_the_stop() {
    let app = Running::start(&new_folder()).await;
    let session = app.mcp_session().await;
    let stream = app
        .request(Method::GET, "/mcp")
        .header("Mcp-Session-Id", session)
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    tokio::time::timeout(std::time::Duration::from_secs(5), app.stop())
        .await
        .expect("stops while a client is connected");
}
