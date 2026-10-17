//! Connections HTTP interfaces: contract endpoints + /explorer tools list.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::modules::connections::application::ConnectionsService;
use crate::modules::connections::domain::ConnectionInput;
use crate::modules::identity::interfaces::AuthUser;
use crate::platform::ApiError;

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
        .route("/api/v1/tools", axum::routing::get(list_tools))
}
