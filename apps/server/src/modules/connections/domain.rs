//! Connections domain: entity, value objects, naming rules.

use base64::Engine;
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, FromRow, serde::Serialize)]
pub struct Connection {
    pub id: Uuid,
    pub owner_user_id: Uuid,
    /// Stable, rename-safe namespace key used in gateway tool names (`{slug}__{tool}`).
    pub slug: String,
    pub display_name: String,
    pub description: Option<String>,
    pub server_url: String,
    pub transport_type: String,
    pub auth_type: String,
    pub status: String,
    pub enabled: bool,
    pub last_connected_at: Option<time::OffsetDateTime>,
    pub last_test_at: Option<time::OffsetDateTime>,
    pub last_test_ok: Option<bool>,
    pub created_at: time::OffsetDateTime,
    pub updated_at: time::OffsetDateTime,
}

/// Owner-supplied input for create/update/validate (PLAN §6 metadata).
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ConnectionInput {
    pub display_name: String,
    pub description: Option<String>,
    pub server_url: String,
    pub auth_type: String,
    /// Provider secret for auth_type=bearer; write-only, never returned.
    pub credential: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthType {
    None,
    Bearer,
    Oauth,
}

impl AuthType {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "none" => Ok(Self::None),
            "bearer" => Ok(Self::Bearer),
            "oauth" => Ok(Self::Oauth),
            other => Err(format!("unsupported auth_type: {other}")),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Bearer => "bearer",
            Self::Oauth => "oauth",
        }
    }
}

/// Result of a reachability/protocol test (contract `TestResult`).
#[derive(Debug, Clone, serde::Serialize)]
pub struct TestResult {
    pub ok: bool,
    pub latency_ms: Option<i64>,
    pub server_info: Option<ServerInfo>,
    pub error: Option<TestError>,
    pub checked_at: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub protocol_version: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TestError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    #[error("{0}")]
    Validation(String),
    #[error("connection not found")]
    NotFound,
    #[error("connection already exists")]
    Duplicate,
    #[error("network or protocol failure: {0}")]
    Upstream(String),
    #[error("ssrf blocked")]
    Ssrf(crate::platform::ssrf::SsrfError),
    #[error("database error")]
    Database(#[from] sqlx::Error),
}

impl From<crate::platform::ssrf::SsrfError> for ConnectionError {
    fn from(e: crate::platform::ssrf::SsrfError) -> Self {
        Self::Ssrf(e)
    }
}

impl From<ConnectionError> for crate::platform::ApiError {
    fn from(err: ConnectionError) -> Self {
        use crate::platform::ApiError;
        match &err {
            ConnectionError::Validation(msg) => ApiError::validation(msg.clone()),
            ConnectionError::NotFound => ApiError::not_found(),
            ConnectionError::Duplicate => {
                ApiError::conflict("a connection with this name already exists")
            }
            ConnectionError::Upstream(msg) => ApiError::upstream_unavailable(msg.clone()),
            ConnectionError::Ssrf(e) => ApiError::validation(format!("invalid server URL: {e}")),
            ConnectionError::Database(e) => ApiError::internal(format!("database error: {e}")),
        }
    }
}

/// Slug generation: rename-stable namespace key.
/// Lowercase, alphanumerics and dashes; ends alphanumeric.
pub fn slug_from_display_name(display_name: &str) -> String {
    let mut slug = String::with_capacity(display_name.len().min(48));
    let mut last_dash = true; // leading dash gets trimmed by `last_dash` guard
    for ch in display_name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 40 {
            break;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        return "connection".to_string();
    }
    slug
}

/// PKCE S256 pair per RFC 7636: 43-char url-safe verifier + base64url(sha256(verifier)).
pub fn generate_pkce() -> (String, String) {
    use rand::TryRngCore;
    use sha2::Digest;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .expect("OS CSPRNG unavailable");
    let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn sha256_hex(input: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(input.as_bytes()))
}

/// Hashes an OAuth flow state for at-rest comparison (single-use rows).
pub fn hash_flow_state(state: &str) -> String {
    sha256_hex(state)
}

/// The OAuth token envelope document stored (encrypted) in the credential vault.
/// Providers differ in fields; ensure rotations keep at least one usable token.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OAuthTokenDocument {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    /// RFC3339 expiry of the access token (None = no expiry reported).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Cache of the provider's token endpoint (avoids re-discovery per refresh).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_endpoint: Option<String>,
}

/// Namespaces upstream tool names into `{slug}__{name}`. Upstream tool names
/// must be `[a-zA-Z0-9_-]{1,64}` (MCP tool naming constraint); both parts are
/// sanitized, collisions get a deterministic `_N` suffix ordered by
/// (connection id, tool name).
pub fn gateway_tool_name(slug: &str, upstream_tool_name: &str) -> String {
    let sanitized = sanitize_tool_part(upstream_tool_name);
    format!("{}__{}", sanitize_tool_part(slug), sanitized)
}

pub fn sanitize_tool_part(input: &str) -> String {
    if input.is_empty() {
        return "_".to_string();
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.len() > 64 {
        out = out.chars().take(64).collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_is_stable_and_safe() {
        assert_eq!(slug_from_display_name("Notion Prod"), "notion-prod");
        assert_eq!(slug_from_display_name("  GitHub  "), "github");
        assert_eq!(slug_from_display_name("a!!b"), "a-b");
        assert_eq!(slug_from_display_name("!!!"), "connection");
        assert_eq!(slug_from_display_name("-lead"), "lead");
        assert_eq!(slug_from_display_name("비영어문자"), "connection");
    }

    #[test]
    fn tool_names_are_namespaced_and_sanitized() {
        assert_eq!(gateway_tool_name("notion", "search"), "notion__search");
        assert_eq!(
            gateway_tool_name("notion", "create page"),
            "notion__create_page"
        );
        assert_eq!(gateway_tool_name("test_red", "x.y"), "test_red__x_y");
        let long = "a".repeat(30);
        let name = gateway_tool_name(&long, &("b".repeat(40)));
        assert!(name.len() <= 64 + 64 + 2);
        assert_eq!(name, format!("{}__{}", long, "b".repeat(40)));
    }

    #[test]
    fn tool_names_do_not_allow_other_characters() {
        let name = gateway_tool_name("s", "🚀rock");
        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        );
    }
}
