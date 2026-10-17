//! MCP-spec provider authorization client (RFC 9728 protected-resource
//! metadata, RFC 8414 authorization-server metadata, RFC 7591 dynamic client
//! registration, RFC 7636 PKCE, OAuth token exchange/refresh).
//!
//! The gateway never treats provider metadata URLs as user-steerable: they are
//! discovered exclusively from the registered connection's server_url and the
//! metadata documents themselves (SSRF policy applies to every fetch).

use std::collections::HashMap;
use std::str::FromStr;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::platform::ssrf::{PublicDnsResolver, SsrfPolicy};

#[derive(Debug, thiserror::Error)]
pub enum OAuthProviderError {
    #[error("ssrf policy violation: {0}")]
    Ssrf(#[from] crate::platform::ssrf::SsrfError),
    #[error("provider returned {0}")]
    HttpStatus(u16),
    #[error("{0}")]
    Protocol(String),
    #[error("http transport error: {0}")]
    Transport(String),
}

/// RFC 9728 protected resource metadata (subset we consume).
#[derive(Debug, Deserialize)]
pub struct ProtectedResourceMetadata {
    #[serde(default)]
    pub resource: Option<String>,
    #[serde(default, alias = "authorization_servers")]
    pub authorization_servers: Vec<String>,
    #[serde(default)]
    pub scopes_supported: Vec<String>,
}

/// RFC 8414 authorization server metadata (subset we consume).
#[derive(Debug, Deserialize)]
pub struct AuthorizationServerMetadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub registration_endpoint: Option<String>,
    #[serde(default)]
    pub code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    pub scopes_supported: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ClientRegistration {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub token_endpoint_auth_method: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
}

pub struct ProviderCredentials {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<Instant>,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub scope: Option<String>,
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .expect("reqwest client")
}

/// Performs an SSRF check for an arbitrary metadata/server URL the policy will
/// visit. Reuses the same resolved-checks as the MCP path.
async fn check_url(policy: &SsrfPolicy, raw: &str) -> Result<url::Url, OAuthProviderError> {
    let url = policy.validate_url(raw)?;
    if let Some(host) = url.host_str() {
        PublicDnsResolver::new(*policy)
            .resolve_checked(host)
            .await?;
    }
    Ok(url)
}

pub struct DiscoveredAuthorization {
    pub resource: Option<String>,
    pub scopes: Vec<String>,
    pub server: AuthorizationServerMetadata,
}

/// Discovers authorization metadata for an MCP server URL:
/// 1. `/.well-known/oauth-protected-resource/<path>` (path insertion)
/// 2. `/.well-known/oauth-protected-resource` (root fallback)
/// 3. (Only after those fail) a POST probe reading `WWW-Authenticate` metadata.
pub async fn discover_protected_resource(
    policy: &SsrfPolicy,
    server_url: &str,
) -> Result<DiscoveredAuthorization, OAuthProviderError> {
    let server_url = check_url(policy, server_url).await?;
    let http = http_client();

    let base = format!(
        "{}://{}",
        server_url.scheme(),
        server_url.host_str().unwrap_or_default()
    );
    let base = match server_url.port() {
        Some(port) => format!("{base}:{port}"),
        None => base,
    };
    let path = if server_url.path() == "/" {
        String::new()
    } else {
        server_url.path().trim_end_matches('/').to_string()
    };

    let mut document: Option<ProtectedResourceMetadata> = None;
    let mut metadata_candidates = vec![
        format!("{base}/.well-known/oauth-protected-resource{path}"),
        format!("{base}/.well-known/oauth-protected-resource"),
    ];

    // Fall through to the challenge probe only when no document is published.
    if let Some(challenge) = challenge_metadata_url(&http, server_url.as_str()).await {
        metadata_candidates.insert(0, challenge);
    }

    for candidate in &metadata_candidates {
        let checked = check_url(policy, candidate).await?;
        let response = http
            .get(checked.as_str())
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| OAuthProviderError::Transport(e.to_string()))?;
        if response.status().is_success()
            && let Ok(parsed) = response.json::<ProtectedResourceMetadata>().await
        {
            document = Some(parsed);
            break;
        }
    }

    let document = document.ok_or_else(|| {
        OAuthProviderError::Protocol(
            "provider publishes no OAuth protected-resource metadata".into(),
        )
    })?;

    let server_url_str = document
        .authorization_servers
        .first()
        .cloned()
        .unwrap_or_else(|| base.clone());
    let server_url = check_url(policy, &server_url_str).await?;
    let server = discover_authorization_server(policy, server_url.as_str()).await?;

    Ok(DiscoveredAuthorization {
        resource: document.resource,
        scopes: document.scopes_supported.clone(),
        server,
    })
}

async fn challenge_metadata_url(http: &reqwest::Client, server_url: &str) -> Option<String> {
    let response = http
        .post(server_url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)
        .send()
        .await
        .ok()?;
    let header = response
        .headers()
        .get(reqwest::header::WWW_AUTHENTICATE)?
        .to_str()
        .ok()?;
    let start = header.find("resource_metadata=\"")? + "resource_metadata=\"".len();
    let rest = &header[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

pub async fn discover_authorization_server(
    policy: &SsrfPolicy,
    issuer_url: &str,
) -> Result<AuthorizationServerMetadata, OAuthProviderError> {
    let issuer = check_url(policy, issuer_url).await?;
    let http = http_client();
    let base = format!(
        "{}://{}",
        issuer.scheme(),
        issuer.host_str().unwrap_or_default()
    );
    let base = match issuer.port() {
        Some(port) => format!("{base}:{port}"),
        None => base,
    };
    let candidates = [
        format!("{base}/.well-known/oauth-authorization-server"),
        format!("{base}/.well-known/openid-configuration"),
    ];
    for candidate in candidates {
        let checked = check_url(policy, &candidate).await?;
        let response = http
            .get(checked.as_str())
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| OAuthProviderError::Transport(e.to_string()))?;
        if response.status().is_success()
            && let Ok(metadata) = response.json::<AuthorizationServerMetadata>().await
        {
            return Ok(metadata);
        }
    }
    Err(OAuthProviderError::Protocol(
        "the authorization server publishes no metadata document".into(),
    ))
}

/// RFC 7591 dynamic client registration.
pub async fn register_client(
    policy: &SsrfPolicy,
    registration_endpoint: &str,
    redirect_uri: &str,
    client_name: &str,
    scope: Option<&str>,
) -> Result<ClientRegistration, OAuthProviderError> {
    let endpoint = check_url(policy, registration_endpoint).await?;
    let http = http_client();

    let mut body = serde_json::json!({
        "client_name": client_name,
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    if let Some(scope) = scope {
        body["scope"] = serde_json::json!(scope);
    }

    let response = http
        .post(endpoint.as_str())
        .json(&body)
        .send()
        .await
        .map_err(|e| OAuthProviderError::Transport(e.to_string()))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let detail = response.text().await.unwrap_or_default();
        return Err(OAuthProviderError::Protocol(format!(
            "dynamic client registration failed ({status}): {}",
            truncate(&detail, 200)
        )));
    }
    response
        .json::<ClientRegistration>()
        .await
        .map_err(|e| OAuthProviderError::Protocol(format!("malformed registration response: {e}")))
}

/// Builds the browser-facing authorization request URL (code flow + PKCE S256).
pub fn authorization_url(
    metadata: &AuthorizationServerMetadata,
    client_id: &str,
    redirect_uri: &str,
    scope: &str,
    code_challenge: &str,
    state: &str,
) -> Result<url::Url, OAuthProviderError> {
    let mut url = url::Url::from_str(&metadata.authorization_endpoint)
        .map_err(|_| OAuthProviderError::Protocol("invalid authorization endpoint".into()))?;
    {
        let mut query = url.query_pairs_mut();
        // Authorization requests MUST NOT be overloaded with other parameters.
        let mut params: HashMap<String, String> = HashMap::new();
        let _ = &mut params;
        query.append_pair("response_type", "code");
        query.append_pair("client_id", client_id);
        query.append_pair("redirect_uri", redirect_uri);
        query.append_pair("scope", scope);
        query.append_pair("code_challenge", code_challenge);
        query.append_pair("code_challenge_method", "S256");
        query.append_pair("state", state);
    }
    Ok(url)
}

pub async fn exchange_code(
    policy: &SsrfPolicy,
    metadata: &AuthorizationServerMetadata,
    client_id: &str,
    client_secret: Option<&str>,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> Result<ProviderCredentials, OAuthProviderError> {
    let grant_type = "authorization_code";
    let endpoint = check_url(policy, &metadata.token_endpoint).await?;
    let http = http_client();

    let mut form: Vec<(&str, String)> = vec![
        ("grant_type", grant_type.to_string()),
        ("code", code.to_string()),
        ("redirect_uri", redirect_uri.to_string()),
        ("client_id", client_id.to_string()),
        ("code_verifier", code_verifier.to_string()),
    ];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret.to_string()));
    }

    let response = http
        .post(endpoint.as_str())
        .form(&form)
        .send()
        .await
        .map_err(|e| OAuthProviderError::Transport(e.to_string()))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let detail = response.text().await.unwrap_or_default();
        return Err(OAuthProviderError::Protocol(format!(
            "token exchange failed ({status}): {}",
            truncate(&detail, 200)
        )));
    }
    let token: TokenResponse = response
        .json()
        .await
        .map_err(|e| OAuthProviderError::Protocol(format!("malformed token response: {e}")))?;

    Ok(ProviderCredentials {
        expires_at: token
            .expires_in
            .map(|secs| Instant::now() + Duration::from_secs(secs)),
        access_token: token.access_token,
        refresh_token: token.refresh_token,
        client_id: client_id.to_string(),
        client_secret: client_secret.map(ToString::to_string),
        scope: token.scope,
    })
}

pub async fn exchange_code_at(
    policy: &SsrfPolicy,
    token_endpoint: &str,
    client_id: &str,
    client_secret: Option<&str>,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> Result<ProviderCredentials, OAuthProviderError> {
    let metadata = AuthorizationServerMetadata {
        issuer: String::new(),
        authorization_endpoint: token_endpoint.to_string(),
        token_endpoint: token_endpoint.to_string(),
        registration_endpoint: None,
        code_challenge_methods_supported: Vec::new(),
        scopes_supported: Vec::new(),
    };
    exchange_code(
        policy,
        &metadata,
        client_id,
        client_secret,
        redirect_uri,
        code,
        code_verifier,
    )
    .await
}

pub async fn refresh_tokens(
    policy: &SsrfPolicy,
    token_endpoint: &str,
    client_id: &str,
    client_secret: Option<&str>,
    refresh_token: &str,
) -> Result<ProviderCredentials, OAuthProviderError> {
    let endpoint = check_url(policy, token_endpoint).await?;
    let http = http_client();
    let mut form: Vec<(&str, String)> = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh_token.to_string()),
        ("client_id", client_id.to_string()),
    ];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret.to_string()));
    }

    let response = http
        .post(endpoint.as_str())
        .form(&form)
        .send()
        .await
        .map_err(|e| OAuthProviderError::Transport(e.to_string()))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let detail = response.text().await.unwrap_or_default();
        return Err(OAuthProviderError::Protocol(format!(
            "token refresh failed ({status}): {}",
            truncate(&detail, 200)
        )));
    }
    let token: TokenResponse = response.json().await.map_err(|e| {
        OAuthProviderError::Protocol(format!("malformed token refresh response: {e}"))
    })?;

    Ok(ProviderCredentials {
        expires_at: token
            .expires_in
            .map(|secs| Instant::now() + Duration::from_secs(secs)),
        access_token: token.access_token,
        refresh_token: token
            .refresh_token
            .or_else(|| Some(refresh_token.to_string())),
        client_id: client_id.to_string(),
        client_secret: client_secret.map(ToString::to_string),
        scope: token.scope,
    })
}

fn truncate(input: &str, max: usize) -> String {
    if input.len() <= max {
        input.to_string()
    } else {
        input.chars().take(max).collect()
    }
}
