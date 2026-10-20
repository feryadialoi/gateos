//! /mcp downstream OAuth 2.1 authorization server (MCP auth framework):
//! protected-resource + AS metadata, dynamic client registration, browser
//! consent through the user's GateOS SSO session, token exchange and
//! refresh. SECURITY-SENSITIVE.

use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use super::clientauth;
use crate::app_state::AppState;
use crate::modules::identity::interfaces::AuthUser;
use crate::platform::ApiError;

const FLOW_TTL: Duration = Duration::from_secs(600);

fn from_json_redirects(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Exact match against the registration; an empty registered list or no
/// list at all means loopback-only (RFC 8252 §7.3): scheme+host must match
/// the request, but the port may vary (agent callback servers bind ephemeral
/// ports).
fn redirect_uri_allowed(requested: &str, registered: &[String]) -> bool {
    let parsed = match url::Url::parse(requested) {
        Ok(parsed) => parsed,
        Err(_) => return false,
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let loopback_host = parsed
        .host_str()
        .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]"));

    if registered.is_empty() {
        return loopback_host;
    }
    if registered.iter().any(|u| u == requested) {
        return true;
    }
    if loopback_host {
        // Same loopback host + scheme, port free.
        registered
            .iter()
            .filter_map(|candidate| url::Url::parse(candidate).ok())
            .any(|candidate| {
                candidate.scheme() == parsed.scheme()
                    && candidate.host_str().unwrap_or_default()
                        == parsed.host_str().unwrap_or_default()
            })
    } else {
        false
    }
}

fn public_mcp_url(state: &AppState) -> String {
    format!(
        "{}/mcp",
        state.config.public_mcp_base_url.trim_end_matches('/')
    )
}

fn public_issuer(state: &AppState) -> String {
    state
        .config
        .public_mcp_base_url
        .trim_end_matches('/')
        .to_string()
}

fn browser_authorize_url(state: &AppState) -> String {
    state
        .config
        .browser_base_url
        .as_str()
        .trim_end_matches('/')
        .to_string()
        + "/auth/client-app/authorize"
}

// ---------------------------------------------------------------------------
// Metadata (RFC 9728 + RFC 8414)
// ---------------------------------------------------------------------------

pub async fn protected_resource_metadata(State(state): State<AppState>) -> Response {
    let resource = public_mcp_url(&state);
    resource_metadata(state, resource).into_response()
}

/// Path-form metadata for a virtual endpoint: the resource is the exact
/// /mcp/v/{endpoint} URL so the agent's `resource` parameter matches what it
/// connects to (scope pinning then happens at consent time, ADR-0007).
pub async fn protected_resource_metadata_endpoint(
    State(state): State<AppState>,
    axum::extract::Path(endpoint): axum::extract::Path<String>,
) -> Response {
    let resource = format!(
        "{}/mcp/v/{}",
        state.config.public_mcp_base_url.trim_end_matches('/'),
        endpoint
    );
    resource_metadata(state, resource).into_response()
}

fn resource_metadata(state: AppState, resource: String) -> impl IntoResponse {
    let authorization_servers = serde_json::json!([public_issuer(&state)]);
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "resource": resource,
            "authorization_servers": authorization_servers,
            "scopes_supported": ["mcp"],
            "bearer_methods_supported": ["header"],
        })),
    )
}

pub async fn authorization_server_metadata(State(state): State<AppState>) -> Response {
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "issuer": public_issuer(&state),
            "authorization_endpoint": browser_authorize_url(&state),
            "token_endpoint": format!("{}/oauth/token", public_issuer(&state)),
            "registration_endpoint": format!("{}/oauth/register", public_issuer(&state)),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "scopes_supported": ["mcp"],
        })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// Dynamic client registration
// ---------------------------------------------------------------------------

/// POST /oauth/register
pub async fn register(
    State(state): State<AppState>,
    Json(req): Json<clientauth::RegistrationRequest>,
) -> Response {
    // Registration is intentionally open (agent-driven flows) but bounded by
    // the route-level rate limit; ids are hashed at rest.
    match clientauth::register_client(&state.pool, &req).await {
        Ok((client_id, row)) => {
            crate::modules::audit::record(
                &state.pool,
                None,
                "client_app.registered",
                Some("mcp_client_registration"),
                None,
                serde_json::json!({ "name": req.client_name.trim() }),
            )
            .await;
            // Full RFC 7591 registration response — strict agents validate it.
            (
                StatusCode::CREATED,
                Json(serde_json::json!({
                    "client_id": client_id,
                    "client_id_issued_at": row.created_at.unix_timestamp(),
                    "client_name": row.client_name,
                    "redirect_uris": from_json_redirects(&row.redirect_uris),
                    "token_endpoint_auth_method": "none",
                    "grant_types": ["authorization_code", "refresh_token"],
                    "response_types": ["code"],
                })),
            )
                .into_response()
        }
        Err(e) => ApiError::from(e).into_response(),
    }
}

// ---------------------------------------------------------------------------
// Browser-side authorize flow
// ---------------------------------------------------------------------------

const PKCE_CODE_CHALLENGE_LEN_MIN: usize = 43;

#[derive(Deserialize)]
pub struct AuthorizeQuery {
    client_id: String,
    redirect_uri: String,
    response_type: Option<String>,
    code_challenge: String,
    code_challenge_method: Option<String>,
    state: Option<String>,
    scope: Option<String>,
}

/// GET /auth/client-app/authorize — the agent's browser lands here.
/// Validates the registration, creates a flow, redirects the user to the
/// consent page. If not signed in yet, the redirect-to-apply keeps `next`.
pub async fn authorize(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<AuthorizeQuery>,
) -> Response {
    // 1) response_type=code + PKCE S256 are required (no implicit grant).
    if q.response_type.as_deref() != Some("code") {
        return consent_error_page(
            &state,
            "unsupported response_type; this server issues authorization codes only",
        );
    }
    if q.code_challenge_method
        .as_deref()
        .map(|m| !m.eq_ignore_ascii_case("S256"))
        .unwrap_or(true)
    {
        return consent_error_page(&state, "PKCE S256 is required");
    }
    if q.code_challenge.len() < PKCE_CODE_CHALLENGE_LEN_MIN {
        return consent_error_page(&state, "invalid code_challenge");
    }

    // 2) The client must be registered and the redirect_uri exact-matched.
    let registration = match clientauth::find_registration(&state.pool, &q.client_id).await {
        Ok(Some(registration)) => registration,
        Ok(None) => return consent_error_page(&state, "unknown or revoked client_id"),
        Err(e) => return ApiError::from(e).into_response(),
    };
    let registered: Vec<String> =
        serde_json::from_value(registration.redirect_uris).unwrap_or_default();
    if !redirect_uri_allowed(&q.redirect_uri, &registered) {
        return consent_error_page(
            &state,
            "redirect_uri does not match the client registration",
        );
    }

    let scopes = match q.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(requested) => {
            // Only a bounded set is supported today.
            if requested.split_whitespace().any(|s| s != "mcp") {
                return consent_error_page(&state, "unsupported scope requested");
            }
            "mcp".to_string()
        }
        None => "mcp".to_string(),
    };

    let state_param = q
        .state
        .clone()
        .unwrap_or_else(|| crate::platform::crypto::generate_token(""));

    let flow_id = match clientauth::create_flow(
        &state.pool,
        clientauth::FlowRequest {
            client_id: &q.client_id,
            redirect_uri: &q.redirect_uri,
            run_state: &state_param,
            code_challenge: &q.code_challenge,
            scopes: &scopes,
            // Virtual-server restriction is chosen at consent time (below).
            virtual_server_id: None,
            ttl: FLOW_TTL,
        },
    )
    .await
    {
        Ok(id) => id,
        Err(e) => return ApiError::from(e).into_response(),
    };

    let consent_url = format!(
        "{}/consent?authz_id={}",
        state.config.browser_base_url.as_str().trim_end_matches('/'),
        flow_id
    );
    Redirect::to(&consent_url).into_response()
}

/// GET /api/v1/client-apps/{flow_id} — consent page data (session required).
pub async fn consent_info(
    State(state): State<AppState>,
    _user: AuthUser, // session gating: a live session is required to see the flow
    Path(flow_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let flow = clientauth::flow_by_id(&state.pool, flow_id)
        .await?
        .ok_or(ApiError::not_found())?;
    if flow.user_id.is_some() {
        return Err(ApiError::validation("authorization already completed"));
    }
    let registration = clientauth::find_registration(&state.pool, &flow.client_id_text)
        .await?
        .ok_or(ApiError::not_found())?;

    // Optional choice data for the consent page: the user's active virtual
    // servers, so a client grant can be limited to a single curated server.
    let virtual_servers = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, name FROM virtual_servers \
         WHERE owner_user_id = $1 AND status = 'active' ORDER BY created_at ASC",
    )
    .bind(_user.user_id)
    .fetch_all(&state.pool)
    .await
    .unwrap_or_default();

    Ok(Json(serde_json::json!({
        "flow_id": flow_id,
        "client_name": registration.client_name,
        "scopes": flow.scopes,
        "redirect_uri": flow.redirect_uri,
        "virtual_servers": virtual_servers
            .iter()
            .map(|(id, name)| serde_json::json!({ "id": id, "name": name }))
            .collect::<Vec<_>>(),
    })))
}

/// POST /api/v1/client-apps/{flow_id}/approve — issue the code + redirect URL.
/// The consent UI may pass an optional `virtual_server_id` restricting the
/// grant to a single owned, active virtual server (ADR-0007). The scope is
/// validated here and inherited by the grant; it can never be widened
/// afterwards (refresh rotations carry it as-is).
pub async fn approve(
    State(state): State<AppState>,
    user: AuthUser,
    Path(flow_id): Path<Uuid>,
    body: axum::body::Bytes,
) -> Result<Json<serde_json::Value>, ApiError> {
    let flow = clientauth::flow_by_id(&state.pool, flow_id)
        .await?
        .ok_or(ApiError::not_found())?;
    if flow.user_id.is_some_and(|owner| owner != user.user_id) {
        return Err(ApiError::not_found());
    }

    let requested_scope: Option<serde_json::Value> = if body.is_empty() {
        None
    } else {
        Some(
            serde_json::from_slice(&body)
                .map_err(|_| ApiError::validation("invalid consent body"))?,
        )
    };
    let virtual_server_choice: Option<Uuid> = requested_scope
        .as_ref()
        .and_then(|b| b.get("virtual_server_id"))
        .and_then(serde_json::Value::as_str)
        .and_then(|raw| raw.parse::<Uuid>().ok());
    if let Some(vs_id) = virtual_server_choice {
        // Ownership + active-checked: a foreign or non-active server id is
        // indistinguishable from a missing one.
        let owned = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM virtual_servers \
             WHERE id = $1 AND owner_user_id = $2 AND status = 'active'",
        )
        .bind(vs_id)
        .bind(user.user_id)
        .fetch_optional(&state.pool)
        .await
        .map_err(|e| ApiError::internal(format!("consent scope lookup failed: {e}")))?;
        if owned.is_none() {
            return Err(ApiError::validation(
                "virtual_server_id does not reference an active owned virtual server",
            ));
        }
    }

    let code = clientauth::issue_code(&state.pool, flow_id, user.user_id, virtual_server_choice)
        .await
        .map_err(ApiError::from)?;

    crate::modules::audit::record(
        &state.pool,
        Some(user.user_id),
        "client_app.authorized",
        Some("client_app"),
        Some(user.user_id),
        serde_json::json!({
            "scopes": flow.scopes,
            "virtual_server_id": virtual_server_choice,
        }),
    )
    .await;

    // Rebuild the redirect with code + original state (the agent verifies it).
    let mut redirect = url::Url::parse(&flow.redirect_uri)
        .map_err(|_| ApiError::validation("stored redirect_uri is invalid"))?;
    redirect
        .query_pairs_mut()
        .append_pair("code", &code)
        .append_pair("state", &flow.run_state);

    Ok(Json(serde_json::json!({
        "redirect_url": redirect.to_string()
    })))
}

fn consent_error_page(state: &AppState, message: &str) -> Response {
    let target = format!(
        "{}/consent?error={}",
        state.config.browser_base_url.as_str().trim_end_matches('/'),
        url::form_urlencoded::byte_serialize(message.as_bytes()).collect::<String>()
    );
    Redirect::to(&target).into_response()
}

// ---------------------------------------------------------------------------
// Token endpoint
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TokenRequest {
    grant_type: String,
    code: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
    client_id: String,
    redirect_uri: Option<String>,
}

/// POST /oauth/token — form-encoded (OAuth 2.1 compatible) although agents
/// typically send JSON; both are accepted.
pub async fn token_endpoint(State(state): State<AppState>, body: String) -> Response {
    let request: TokenRequest = if body.trim_start().starts_with('{') {
        match serde_json::from_str(&body) {
            Ok(r) => r,
            Err(e) => return token_error(format!("malformed request: {e}")),
        }
    } else {
        match serde_urlencoded_form(&body) {
            Ok(r) => r,
            Err(e) => return token_error(format!("malformed form body: {e}")),
        }
    };

    let result = match request.grant_type.as_str() {
        "authorization_code" => {
            let Some(code) = request.code.as_deref().filter(|c| !c.is_empty()) else {
                return token_error(
                    "code is required for the authorization_code grant".to_string(),
                );
            };
            let Some(verifier) = request.code_verifier.as_deref().filter(|c| !c.is_empty()) else {
                return token_error("code_verifier is required (PKCE)".to_string());
            };
            let Some(redirect_uri) = request.redirect_uri.as_deref().filter(|c| !c.is_empty())
            else {
                return token_error("redirect_uri is required".to_string());
            };
            clientauth::exchange_code(
                &state.pool,
                code,
                &request.client_id,
                redirect_uri,
                verifier,
            )
            .await
        }
        "refresh_token" => {
            let Some(refresh_token) = request.refresh_token.as_deref().filter(|t| !t.is_empty())
            else {
                return token_error("refresh_token is required".to_string());
            };
            clientauth::refresh_grant(&state.pool, refresh_token, &request.client_id).await
        }
        other => return token_error(format!("unsupported grant_type: {other}")),
    };

    match result {
        Ok(issued) => (
            StatusCode::OK,
            Json(serde_json::json!({
                "access_token": issued.access_token,
                "token_type": "Bearer",
                "expires_in": issued.expires_in,
                "refresh_token": issued.refresh_token,
                "scope": issued.scopes,
            })),
        )
            .into_response(),
        Err(e) => token_error(e.to_string()),
    }
}

fn serde_urlencoded_form(body: &str) -> Result<TokenRequest, String> {
    result_from_pairs(
        url::form_urlencoded::parse(body.as_bytes()).map(|(k, v)| (k.to_string(), v.to_string())),
    )
}

fn result_from_pairs<I>(pairs: I) -> Result<TokenRequest, String>
where
    I: IntoIterator<Item = (String, String)>,
{
    let mut map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for (k, v) in pairs {
        map.insert(k, v);
    }
    let mut grab = |key: &str| map.remove(key);
    Ok(TokenRequest {
        grant_type: grab("grant_type").ok_or("grant_type is required")?,
        code: grab("code"),
        code_verifier: grab("code_verifier"),
        refresh_token: grab("refresh_token"),
        client_id: grab("client_id").ok_or("client_id is required")?,
        redirect_uri: grab("redirect_uri"),
    })
}

fn token_error(message: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": "invalid_request", "error_description": message })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// Connected apps (management API)
// ---------------------------------------------------------------------------

/// GET /api/v1/client-apps
pub async fn list_connected_apps(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let items = clientauth::list_grants_for_owner(&state.pool, user.user_id).await?;
    Ok(Json(serde_json::json!({ "items": items })))
}

/// DELETE /api/v1/client-apps/{id} — revoke a grant; the agent loses access.
pub async fn revoke_connected_app(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let revoked = clientauth::revoke_grant(&state.pool, user.user_id, id).await?;
    if revoked {
        crate::modules::audit::record(
            &state.pool,
            Some(user.user_id),
            "client_app.revoked",
            Some("client_app"),
            Some(id),
            serde_json::json!({}),
        )
        .await;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}
