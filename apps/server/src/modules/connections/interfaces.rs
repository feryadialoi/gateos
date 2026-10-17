//! Connections HTTP interfaces: contract endpoints + /explorer tools list.

use axum::Json;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::modules::connections::application::ConnectionsService;
use crate::modules::connections::domain::ConnectionInput;
use crate::modules::identity::interfaces::AuthUser;
use crate::platform::ApiError;

// ---------------------------------------------------------------------------
// provider OAuth authorization flow
// ---------------------------------------------------------------------------

/// POST /api/v1/connections/{id}/authorize — starts the provider OAuth flow
/// and returns the browser-facing authorization URL (adapter for the wizard /
/// connection detail "Authorize with provider" action).
pub async fn start_authorization(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(
        svc(&state).start_authorization(user.user_id, id).await?,
    ))
}

#[derive(Deserialize)]
pub struct ProviderCallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// GET /auth/provider/callback — the provider redirects the browser here.
/// Validates the flow, exchanges the code, stores tokens, redirects to the
/// connection detail page (success or error).
pub async fn provider_callback(
    State(state): State<AppState>,
    Query(q): Query<ProviderCallbackQuery>,
) -> Response {
    let outcome: Result<uuid::Uuid, String> = if let Some(error) = q.error.as_deref() {
        tracing::warn!(provider_error = %error, "provider oauth denied");
        Err(format!("provider returned an error: {error}"))
    } else {
        state
            .connections
            .complete_provider_flow(q.code.as_deref(), q.state.as_deref())
            .await
            .map_err(|e| e.to_string())
    };

    let redirect_target = match outcome {
        Ok(id) => format!(
            "{}/connections/{id}?authorized=1",
            state.config.browser_base_url
        ),
        Err(message) => {
            let encoded =
                url::form_urlencoded::byte_serialize(message.as_bytes()).collect::<String>();
            format!(
                "{}/connections?provider_auth_error={encoded}",
                state.config.browser_base_url
            )
        }
    };

    Redirect::to(redirect_target.as_str()).into_response()
}

fn svc(state: &AppState) -> &ConnectionsService {
    &state.connections
}

#[derive(Deserialize)]
pub struct PathId {
    id: Uuid,
}

// ---------------------------------------------------------------------------
// GET/POST /api/v1/connections
// ---------------------------------------------------------------------------

pub async fn list_connections(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let items = svc(&state).list(user.user_id).await?;
    Ok(Json(serde_json::json!({ "items": items })))
}

pub async fn create_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Json(input): Json<ConnectionInput>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let connection = svc(&state).create(user.user_id, input).await?;
    Ok((StatusCode::CREATED, Json(connection)))
}

// ---------------------------------------------------------------------------
// /api/v1/connections/{id}
// ---------------------------------------------------------------------------

pub async fn get_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(svc(&state).get(user.user_id, id).await?))
}

pub async fn update_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
    Json(input): Json<ConnectionInput>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(svc(&state).update(user.user_id, id, input).await?))
}

pub async fn delete_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
) -> Result<StatusCode, ApiError> {
    let deleted = svc(&state).delete(user.user_id, id).await?;
    if deleted {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

// ---------------------------------------------------------------------------
// actions
// ---------------------------------------------------------------------------

async fn enable_disable(
    state: &AppState,
    user: AuthUser,
    id: Uuid,
    enabled: bool,
) -> Result<Json<serde_json::Value>, ApiError> {
    svc(state)
        .set_enabled(user.user_id, id, enabled)
        .await?
        .map(Json)
        .ok_or(ApiError::not_found())
}

pub async fn enable_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
) -> Result<Json<serde_json::Value>, ApiError> {
    enable_disable(&state, user, id, true).await
}

pub async fn disable_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
) -> Result<Json<serde_json::Value>, ApiError> {
    enable_disable(&state, user, id, false).await
}

pub async fn test_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
) -> Result<Json<crate::modules::connections::domain::TestResult>, ApiError> {
    Ok(Json(svc(&state).test(user.user_id, id).await?))
}

pub async fn refresh_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(svc(&state).refresh(user.user_id, id).await?))
}

pub async fn get_capabilities(
    State(state): State<AppState>,
    user: AuthUser,
    Path(PathId { id }): Path<PathId>,
) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(svc(&state).capabilities(user.user_id, id).await?))
}

// ---------------------------------------------------------------------------
// wizard validation + explorer
// ---------------------------------------------------------------------------

pub async fn validate_connection(
    State(state): State<AppState>,
    user: AuthUser,
    Json(input): Json<ConnectionInput>,
) -> Result<Json<crate::modules::connections::domain::TestResult>, ApiError> {
    // Ownership is irrelevant here (nothing persisted), but the endpoint stays
    // authenticated; subject retained for audit symmetry.
    let _owner = user.user_id;
    Ok(Json(svc(&state).validate_connection(input).await?))
}

pub async fn list_tools(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let items = svc(&state).aggregated_tools(user.user_id).await?;
    Ok(Json(serde_json::json!({ "items": items })))
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route(
            "/api/v1/connections",
            axum::routing::get(list_connections).post(create_connection),
        )
        .route(
            "/api/v1/connections/validate",
            axum::routing::post(validate_connection),
        )
        .route(
            "/api/v1/connections/{id}",
            axum::routing::get(get_connection)
                .patch(update_connection)
                .delete(delete_connection),
        )
        .route(
            "/api/v1/connections/{id}/enable",
            axum::routing::post(enable_connection),
        )
        .route(
            "/api/v1/connections/{id}/disable",
            axum::routing::post(disable_connection),
        )
        .route(
            "/api/v1/connections/{id}/test",
            axum::routing::post(test_connection),
        )
        .route(
            "/api/v1/connections/{id}/refresh",
            axum::routing::post(refresh_connection),
        )
        .route(
            "/api/v1/connections/{id}/capabilities",
            axum::routing::get(get_capabilities),
        )
        .route(
            "/api/v1/connections/{id}/authorize",
            axum::routing::post(start_authorization),
        )
        .route(
            "/auth/provider/callback",
            axum::routing::get(provider_callback),
        )
        .route("/api/v1/tools", axum::routing::get(list_tools))
}
