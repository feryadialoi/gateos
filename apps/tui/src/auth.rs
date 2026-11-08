//! Loopback login (ADR-0008) and session token storage in the OS keychain.
//!
//! 1. Listen on 127.0.0.1:<random port>.
//! 2. Open `<server>/auth/cli/authorize?port&code_challenge&state` in the browser.
//! 3. The signed-in user approves; the browser lands on `/callback?code&state`.
//! 4. POST `/auth/cli/token` with the code and PKCE verifier → session token.

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use sha2::Digest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEYRING_SERVICE: &str = "gateos-tui";
const LOGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

fn entry(server: &url::Url) -> Result<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, server.as_str()).context("open OS keychain")
}

/// The stored session token for this server, if any.
pub fn load_token(server: &url::Url) -> Result<Option<String>> {
    match entry(server)?.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e).context("read session token from OS keychain"),
    }
}

pub fn store_token(server: &url::Url, token: &str) -> Result<()> {
    entry(server)?
        .set_password(token)
        .context("save session token to OS keychain")
}

pub fn delete_token(server: &url::Url) -> Result<()> {
    match entry(server)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e).context("delete session token from OS keychain"),
    }
}

fn random_b64(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

/// Runs the browser login and returns the new session token (not yet stored).
pub async fn login(server: &url::Url) -> Result<String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .context("bind loopback listener")?;
    let port = listener.local_addr()?.port();

    // 32 random bytes → 43-char verifier, the RFC 7636 minimum length.
    let verifier = random_b64(32);
    let challenge = URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(verifier.as_bytes()));
    let state = random_b64(16);

    let mut authorize = server.join("/auth/cli/authorize")?;
    authorize
        .query_pairs_mut()
        .append_pair("port", &port.to_string())
        .append_pair("code_challenge", &challenge)
        .append_pair("state", &state);

    eprintln!("Opening your browser to sign in to GateOS.");
    eprintln!("If it does not open, visit:\n\n  {authorize}\n");
    if let Err(e) = open::that(authorize.as_str()) {
        eprintln!("(could not open a browser: {e})");
    }

    let code = tokio::time::timeout(LOGIN_TIMEOUT, wait_for_code(&listener, &state))
        .await
        .map_err(|_| {
            anyhow!(
                "timed out after {}s waiting for browser approval",
                LOGIN_TIMEOUT.as_secs()
            )
        })??;

    #[derive(serde::Deserialize)]
    struct TokenResponse {
        session_token: String,
    }
    let response = crate::api::http_client()
        .post(server.join("/auth/cli/token")?)
        .json(&serde_json::json!({ "code": code, "code_verifier": verifier }))
        .send()
        .await
        .context("reach GateOS to exchange the login code")?;
    if !response.status().is_success() {
        bail!(
            "code exchange failed: HTTP {} {}",
            response.status().as_u16(),
            response.text().await.unwrap_or_default()
        );
    }
    let body: TokenResponse = response.json().await.context("decode token response")?;
    Ok(body.session_token)
}

/// Accepts loopback requests until one carries `/callback?code&state` with the
/// expected state. Other requests (favicon, stray hits) get a 404.
async fn wait_for_code(listener: &tokio::net::TcpListener, expected_state: &str) -> Result<String> {
    loop {
        let (mut socket, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let n = socket.read(&mut buf).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&buf[..n]);
        let target = request
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("GET "))
            .and_then(|rest| rest.split(' ').next())
            .unwrap_or("");

        let parsed = url::Url::parse(&format!("http://127.0.0.1{target}")).ok();
        let Some(parsed) = parsed.filter(|u| u.path() == "/callback") else {
            let _ = respond(&mut socket, "404 Not Found", "Not found").await;
            continue;
        };
        let param = |key: &str| {
            parsed
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        if param("state").as_deref() != Some(expected_state) {
            let _ = respond(
                &mut socket,
                "400 Bad Request",
                "Login state mismatch. Run `gateos-tui login` again.",
            )
            .await;
            continue;
        }
        let Some(code) = param("code") else {
            let _ = respond(&mut socket, "400 Bad Request", "Missing code.").await;
            continue;
        };
        let _ = respond(
            &mut socket,
            "200 OK",
            "GateOS TUI is signed in. You can close this tab and return to the terminal.",
        )
        .await;
        return Ok(code);
    }
}

async fn respond(
    socket: &mut tokio::net::TcpStream,
    status: &str,
    message: &str,
) -> std::io::Result<()> {
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>GateOS TUI</title>\
         <style>:root{{color-scheme:light dark}}body{{font-family:system-ui,sans-serif;max-width:32rem;margin:4rem auto;padding:0 1rem}}</style>\
         </head><body><p>{message}</p></body></html>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await?;
    socket.shutdown().await
}
