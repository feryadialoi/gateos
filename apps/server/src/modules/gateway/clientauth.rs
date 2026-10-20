//! Client-app authorization grants: the downstream OAuth 2.1 layer that lets
//! MCP clients (coding agents) sign in via the user's GateOS SSO session
//! — browser consent, dynamic registration, code exchange, refresh rotation,
//! revocation. Security-sensitive: hashes at rest throughout, no raw tokens.

use serde::Deserialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

/// Prefix distinguishing client-app OAuth tokens from static gateway
/// credentials (both resolve through /mcp).
pub const CLIENT_TOKEN_PREFIX: &str = "gom_";
pub const REFRESH_PREFIX: &str = "sgmr_";
/// Access token lifetime for client-app grants.
const ACCESS_TTL_SECS: i64 = 30 * 24 * 3600; // 30 days

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct ClientRegistration {
    pub client_name: String,
    pub redirect_uris: serde_json::Value,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub last_used_at: Option<OffsetDateTime>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub revoked_at: Option<OffsetDateTime>,
}

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct GrantView {
    pub id: Uuid,
    pub client_name: String,
    pub scopes: String,
    /// Optional virtual-server scope (ADR-0007): None = all owned connections.
    pub virtual_server_id: Option<Uuid>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub expires_at: OffsetDateTime,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub last_used_at: Option<OffsetDateTime>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub revoked_at: Option<OffsetDateTime>,
}

/// Live grant resolved for a bearer token presented at /mcp.
#[derive(Debug, sqlx::FromRow)]
pub struct GrantVerifier {
    pub id: Uuid,
    pub user_id: Uuid,
    pub client_name: String,
    pub scopes: String,
    pub access_token_hash: String,
    /// Optional virtual-server scope (ADR-0007): None = all owned connections.
    pub virtual_server_id: Option<Uuid>,
}

#[derive(Debug, thiserror::Error)]
pub enum ClientAuthError {
    #[error("invalid input: {0}")]
    Validation(String),
    #[error("database error")]
    Database(#[from] sqlx::Error),
}

impl From<ClientAuthError> for crate::platform::ApiError {
    fn from(err: ClientAuthError) -> Self {
        use crate::platform::ApiError;
        match &err {
            ClientAuthError::Validation(m) => ApiError::validation(m.clone()),
            ClientAuthError::Database(e) => ApiError::internal(format!("database error: {e}")),
        }
    }
}

pub fn hash_token(token: &str) -> String {
    crate::platform::crypto::hash_token(token)
}

// ---------------------------------------------------------------------------
// Registration (RFC 7591 dynamic client registration, public clients only)
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
pub struct RegistrationRequest {
    pub client_name: String,
    /// RFC 7591 wants an array, but several agents send a single string or
    /// nothing at all (relying on loopback-only redirects, RFC 8252 §7.3).
    #[serde(default)]
    pub redirect_uris: Option<serde_json::Value>,
    #[serde(default)]
    pub redirect_uri: Option<String>,
    #[serde(default)]
    pub token_endpoint_auth_method: Option<String>,
    #[serde(default)]
    pub grant_types: Vec<String>,
    #[serde(default)]
    pub response_types: Vec<String>,
}

impl RegistrationRequest {
    /// Normalizes into an exact-match list; an empty list means
    /// "loopback-only redirects" (validated at authorization time).
    fn normalized_redirect_uris(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        match &self.redirect_uris {
            Some(serde_json::Value::Array(items)) => {
                for item in items {
                    if let Some(uri) = item.as_str() {
                        out.push(uri.to_string());
                    }
                }
            }
            Some(serde_json::Value::String(single)) => {
                out.push(single.clone());
            }
            _ => {}
        }
        if let Some(single) = &self.redirect_uri
            && !single.trim().is_empty()
        {
            out.push(single.trim().to_string());
        }
        // Deduplicate while preserving order.
        let mut seen = std::collections::HashSet::new();
        out.retain(|u| seen.insert(u.clone()));
        out
    }
}

pub async fn register_client(
    pool: &PgPool,
    request: &RegistrationRequest,
) -> Result<(String /* client_id */, ClientRegistration), ClientAuthError> {
    let name = request.client_name.trim();
    if name.is_empty() || name.len() > 100 {
        return Err(ClientAuthError::Validation(
            "client_name must be 1-100 characters".into(),
        ));
    }
    let redirect_uris = request.normalized_redirect_uris();
    for uri in &redirect_uris {
        let parsed = url::Url::parse(uri)
            .map_err(|_| ClientAuthError::Validation(format!("invalid redirect_uri: {uri}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(ClientAuthError::Validation(format!(
                "redirect_uri must be http(s): {uri}"
            )));
        }
    }
    if request
        .token_endpoint_auth_method
        .as_deref()
        .map(|m| m != "none")
        .unwrap_or(false)
    {
        return Err(ClientAuthError::Validation(
            "only public clients (token_endpoint_auth_method=none) are supported".into(),
        ));
    }

    let client_id = format!("mcp_{}", crate::platform::crypto::generate_token(""));
    let row: ClientRegistration =
        sqlx::query_as::<_, ClientRegistration>(
            "INSERT INTO mcp_client_registrations (client_id_hash, client_name, redirect_uris) \
         VALUES ($1, $2, $3) \
         RETURNING client_name, redirect_uris, created_at, last_used_at, revoked_at",
        )
        .bind(hash_token(&client_id))
        .bind(name)
        .bind(serde_json::to_value(&redirect_uris).map_err(|_| {
            ClientAuthError::Validation("redirect_uris serialization failed".into())
        })?)
        .fetch_one(pool)
        .await?;

    Ok((client_id, row))
}

pub async fn find_registration(
    pool: &PgPool,
    client_id: &str,
) -> Result<Option<ClientRegistration>, ClientAuthError> {
    let row = sqlx::query_as::<_, ClientRegistration>(
        "SELECT client_name, redirect_uris, created_at, last_used_at, revoked_at \
         FROM mcp_client_registrations WHERE client_id_hash = $1 AND revoked_at IS NULL",
    )
    .bind(hash_token(client_id))
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

// ---------------------------------------------------------------------------
// Authorization flows (consent → code → exchange)
// ---------------------------------------------------------------------------

#[derive(Debug, sqlx::FromRow)]
pub struct FlowRow {
    pub id: Uuid,
    pub client_id_text: String,
    pub redirect_uri: String,
    pub run_state: String,
    pub code_challenge: String,
    pub scopes: String,
    pub user_id: Option<Uuid>,
    pub code_hash: Option<String>,
    pub virtual_server_id: Option<Uuid>,
}

/// Parameters of a fresh authorization flow (avoids an over-long positional
/// signature; the virtual-server restriction is chosen at consent time).
pub struct FlowRequest<'a> {
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub run_state: &'a str,
    pub code_challenge: &'a str,
    pub scopes: &'a str,
    pub virtual_server_id: Option<Uuid>,
    pub ttl: std::time::Duration,
}

pub async fn create_flow(pool: &PgPool, request: FlowRequest<'_>) -> Result<Uuid, ClientAuthError> {
    // Opportunistic cleanup of expired flows keeps the table tiny.
    let _ = sqlx::query("DELETE FROM mcp_client_auth_flows WHERE expires_at < now()")
        .execute(pool)
        .await;

    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO mcp_client_auth_flows \
         (client_id_text, redirect_uri, run_state, code_challenge, scopes, virtual_server_id, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(secs => $7)) RETURNING id",
    )
    .bind(request.client_id)
    .bind(request.redirect_uri)
    .bind(request.run_state)
    .bind(request.code_challenge)
    .bind(request.scopes)
    .bind(request.virtual_server_id)
    .bind(request.ttl.as_secs() as f64)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

/// Associates a flow with the consenting user and issues the authorization
/// code. `virtual_server_choice` stores the consent-time restriction (owned +
/// active validated by the caller); it can never widen an existing choice.
pub async fn issue_code(
    pool: &PgPool,
    flow_id: Uuid,
    user_id: Uuid,
    virtual_server_choice: Option<Uuid>,
) -> Result<String, ClientAuthError> {
    let code = crate::platform::crypto::generate_token("");
    let result = sqlx::query(
        "UPDATE mcp_client_auth_flows SET user_id = $2, \
         code_hash = $3, code_expires_at = now() + make_interval(secs => $4::int * 60), \
         virtual_server_id = COALESCE($5, virtual_server_id) \
         WHERE id = $1 AND code_hash IS NULL",
    )
    .bind(flow_id)
    .bind(user_id)
    .bind(hash_token(&code))
    .bind(10i32)
    .bind(virtual_server_choice)
    .execute(pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(ClientAuthError::Validation(
            "flow already completed or expired".into(),
        ));
    }
    Ok(code)
}

pub async fn flow_by_id(pool: &PgPool, flow_id: Uuid) -> Result<Option<FlowRow>, ClientAuthError> {
    let row = sqlx::query_as::<_, FlowRow>(
        "SELECT id, client_id_text, redirect_uri, run_state, code_challenge, scopes, \
                user_id, code_hash, virtual_server_id \
         FROM mcp_client_auth_flows WHERE id = $1 AND expires_at > now()",
    )
    .bind(flow_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

// ---------------------------------------------------------------------------
// Grants
// ---------------------------------------------------------------------------

pub struct IssuedTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: i64,
    pub scopes: String,
}

/// Exchanges an authorization code for a grant (one-time; flow row consumed).
pub async fn exchange_code(
    pool: &PgPool,
    code: &str,
    client_id: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> Result<IssuedTokens, ClientAuthError> {
    // PKCE S256: the stored code_challenge is base64url(sha256(verifier)).
    let verifier_hash = {
        use sha2::Digest;
        base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            sha2::Sha256::digest(code_verifier.as_bytes()),
        )
    };

    // Single-use consumption of the flow row: code must be live, unexchanged,
    // bound to the same client + redirect, and PKCE S256 must match.
    let row: Option<(Uuid, Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "DELETE FROM mcp_client_auth_flows \
         WHERE code_hash = $1 AND code_expires_at > now() \
           AND client_id_text = $2 AND redirect_uri = $3 \
           AND code_challenge = $4 \
         RETURNING id, user_id, scopes, virtual_server_id",
    )
    .bind(hash_token(code))
    .bind(client_id)
    .bind(redirect_uri)
    .bind(verifier_hash)
    .fetch_optional(pool)
    .await?;

    let Some((_, user_id, scopes, virtual_server_id)) = row else {
        return Err(ClientAuthError::Validation(
            "invalid authorization code (wrong client, redirect, PKCE, expired, or already used)"
                .into(),
        ));
    };

    issue_new_tokens(pool, user_id, client_id, scopes, virtual_server_id, None).await
}

pub async fn issue_new_tokens(
    pool: &PgPool,
    user_id: Uuid,
    client_id: &str,
    scopes: String,
    virtual_server_id: Option<Uuid>,
    client_name_hint: Option<String>,
) -> Result<IssuedTokens, ClientAuthError> {
    let client_name = match client_name_hint {
        Some(name) => name,
        None => sqlx::query_scalar::<_, String>(
            "SELECT client_name FROM mcp_client_registrations WHERE client_id_hash = $1",
        )
        .bind(hash_token(client_id))
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| ClientAuthError::Validation("unknown client".into()))?,
    };

    let access_token = crate::platform::crypto::generate_token(CLIENT_TOKEN_PREFIX);
    let refresh_token = crate::platform::crypto::generate_token(REFRESH_PREFIX);

    sqlx::query(
        "INSERT INTO mcp_client_grants \
         (user_id, client_id_hash, client_name, access_token_hash, refresh_token_hash, \
          scopes, virtual_server_id, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, now() + make_interval(secs => $8))",
    )
    .bind(user_id)
    .bind(hash_token(client_id))
    .bind(client_name)
    .bind(hash_token(&access_token))
    .bind(hash_token(&refresh_token))
    .bind(&scopes)
    .bind(virtual_server_id)
    .bind(ACCESS_TTL_SECS as f64)
    .execute(pool)
    .await?;

    Ok(IssuedTokens {
        access_token,
        refresh_token: Some(refresh_token),
        expires_in: ACCESS_TTL_SECS,
        scopes,
    })
}

/// Verifies a presented /mcp bearer token against live grants.
pub async fn verify_grant(
    pool: &PgPool,
    token: &str,
) -> Result<Option<GrantVerifier>, ClientAuthError> {
    if !token.starts_with(CLIENT_TOKEN_PREFIX) {
        return Ok(None);
    }
    let row = sqlx::query_as::<_, GrantVerifier>(
        "SELECT id, user_id, client_name, scopes, access_token_hash, virtual_server_id \
         FROM mcp_client_grants \
         WHERE access_token_hash = $1 AND revoked_at IS NULL AND expires_at > now()",
    )
    .bind(hash_token(token))
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

pub async fn record_grant_use(pool: &PgPool, id: Uuid) {
    let _ = sqlx::query("UPDATE mcp_client_grants SET last_used_at = now() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await;
}

pub async fn refresh_grant(
    pool: &PgPool,
    refresh_token: &str,
    client_id: &str,
) -> Result<IssuedTokens, ClientAuthError> {
    let refresh_hash = hash_token(refresh_token);
    // Rotation: the presented refresh token must be live; it is then revoked
    // and replaced atomically with the new pair. The virtual-server scope is
    // carried across rotations, so it cannot be widened by refreshing.
    let row: Option<(Uuid, Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "DELETE FROM mcp_client_grants \
         WHERE refresh_token_hash = $1 AND revoked_at IS NULL AND expires_at > now() \
           AND client_id_hash = $2 \
         RETURNING id, user_id, scopes, virtual_server_id",
    )
    .bind(&refresh_hash)
    .bind(hash_token(client_id))
    .fetch_optional(pool)
    .await?;

    let Some((_, user_id, scopes, virtual_server_id)) = row else {
        return Err(ClientAuthError::Validation(
            "invalid refresh token (unknown, expired, revoked, or client mismatch)".into(),
        ));
    };

    issue_new_tokens(pool, user_id, client_id, scopes, virtual_server_id, None).await
}

pub async fn revoke_grant(
    pool: &PgPool,
    user_id: Uuid,
    grant_id: Uuid,
) -> Result<bool, ClientAuthError> {
    let result = sqlx::query(
        "UPDATE mcp_client_grants SET revoked_at = now() \
         WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL",
    )
    .bind(grant_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn list_grants_for_owner(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<GrantView>, ClientAuthError> {
    let rows = sqlx::query_as::<_, GrantView>(
        "SELECT id, client_name, scopes, virtual_server_id, created_at, expires_at, \
                last_used_at, revoked_at \
         FROM mcp_client_grants WHERE user_id = $1 ORDER BY created_at DESC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}
