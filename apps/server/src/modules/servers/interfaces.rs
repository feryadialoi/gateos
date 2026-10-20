//! Virtual servers management API (browser session authenticated; ADR-0002).
//! Owner context always comes from `AuthUser`, never from request payloads.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use serde::Deserialize;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::modules::identity::interfaces::AuthUser;
use crate::modules::servers::application::{
    MappingInput, MappingUpdateInput, VirtualServerInput, VirtualServerUpdateInput,
};
use crate::modules::servers::domain::VirtualServerError;
use crate::platform::ApiError;

impl From<VirtualServerError> for Response {
    fn from(e: VirtualServerError) -> Response {
        ApiError::from(e).into_response()
    }
}

impl From<ApiError> for Response {
    fn from(e: ApiError) -> Response {
        e.into_response()
    }
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/virtual-servers",
            get(list_servers).post(create_server),
        )
        .route(
            "/api/v1/virtual-servers/{id}",
            get(get_server).patch(update_server).delete(delete_server),
        )
        .route(
            "/api/v1/virtual-servers/{id}/activate",
            post(activate_server),
        )
        .route("/api/v1/virtual-servers/{id}/disable", post(disable_server))
        .route(
            "/api/v1/virtual-servers/{id}/eligible-capabilities",
            get(eligible_capabilities),
        )
        .route(
            "/api/v1/virtual-servers/{id}/mappings",
            get(list_mappings).post(add_mapping),
        )
        .route(
            "/api/v1/virtual-servers/{id}/mappings/{mapping_id}",
            patch(update_mapping).delete(remove_mapping),
        )
        .route(
            "/api/v1/virtual-servers/{id}/validate",
            post(validate_server),
        )
        .route("/api/v1/virtual-servers/{id}/health", get(server_health))
        .route(
            "/api/v1/virtual-servers/{id}/credentials",
            get(list_credentials).post(create_credential),
        )
        .route(
            "/api/v1/virtual-servers/{id}/credentials/{credential_id}",
            delete(revoke_credential),
        )
}

fn precondition_required() -> Response {
    (
        StatusCode::PRECONDITION_REQUIRED,
        Json(serde_json::json!({
            "error": { "code": "precondition_required", "message": "If-Match version header is required" }
        })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// Servers
// ---------------------------------------------------------------------------

async fn list_servers(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let items = state.servers.list_summaries(user.user_id).await?;
    Ok(Json(serde_json::json!({ "items": items })))
}

async fn create_server(
    State(state): State<AppState>,
    user: AuthUser,
    Json(input): Json<VirtualServerInput>,
) -> Response {
    match state.servers.create(user.user_id, input).await {
        Ok(server) => (StatusCode::CREATED, Json(server)).into_response(),
        Err(e) => e.into(),
    }
}

async fn get_server(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<super::domain::VirtualServer>, ApiError> {
    Ok(Json(state.servers.get(user.user_id, id).await?))
}

async fn update_server(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(input): Json<VirtualServerUpdateInput>,
) -> Response {
    let expected = match headers.get("If-Match").and_then(|v| v.to_str().ok()) {
        Some(raw) => match raw.trim().parse::<i64>() {
            Ok(version) => version,
            Err(_) => return ApiError::validation("If-Match must be an integer version").into(),
        },
        None => return precondition_required(),
    };
    match state
        .servers
        .update(user.user_id, id, expected, input)
        .await
    {
        Ok(server) => (StatusCode::OK, Json(server)).into_response(),
        Err(e) => e.into(),
    }
}

async fn delete_server(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Response {
    match state.servers.delete(user.user_id, id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into(),
    }
}

async fn activate_server(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Response {
    match state.servers.activate(user.user_id, id).await {
        Ok(server) => (StatusCode::OK, Json(server)).into_response(),
        Err(e) => e.into(),
    }
}

async fn disable_server(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Response {
    match state.servers.disable(user.user_id, id).await {
        Ok(server) => (StatusCode::OK, Json(server)).into_response(),
        Err(e) => e.into(),
    }
}

// ---------------------------------------------------------------------------
// Capabilities
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct EligibleQuery {
    pub connection_id: Option<Uuid>,
    pub search: Option<String>,
}

async fn eligible_capabilities(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Query(query): Query<EligibleQuery>,
) -> Response {
    match state
        .servers
        .eligible_capabilities(
            user.user_id,
            &id,
            query.connection_id,
            query.search.as_deref(),
        )
        .await
    {
        Ok(items) => (StatusCode::OK, Json(serde_json::json!({ "items": items }))).into_response(),
        Err(e) => e.into(),
    }
}

async fn list_mappings(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Response {
    match state.servers.mapping_views(user.user_id, id).await {
        Ok(items) => (StatusCode::OK, Json(serde_json::json!({ "items": items }))).into_response(),
        Err(e) => e.into(),
    }
}

async fn add_mapping(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(input): Json<MappingInput>,
) -> Response {
    match state.servers.add_mapping(user.user_id, id, input).await {
        Ok(mapping) => (StatusCode::CREATED, Json(mapping)).into_response(),
        Err(e) => e.into(),
    }
}

async fn update_mapping(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, mapping_id)): Path<(Uuid, Uuid)>,
    Json(input): Json<MappingUpdateInput>,
) -> Response {
    match state
        .servers
        .update_mapping(user.user_id, id, mapping_id, input)
        .await
    {
        Ok(mapping) => (StatusCode::OK, Json(mapping)).into_response(),
        Err(e) => e.into(),
    }
}

async fn remove_mapping(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, mapping_id)): Path<(Uuid, Uuid)>,
) -> Response {
    match state
        .servers
        .remove_mapping(user.user_id, id, mapping_id)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into(),
    }
}

async fn validate_server(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Response {
    match state.servers.validate(user.user_id, id).await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => e.into(),
    }
}

async fn server_health(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Response {
    match state.servers.health(user.user_id, id).await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(e) => e.into(),
    }
}

// ---------------------------------------------------------------------------
// Scoped credentials
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize)]
pub struct CredentialInput {
    pub name: String,
}

async fn list_credentials(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Response {
    match state
        .servers
        .list_scoped_credentials(user.user_id, id)
        .await
    {
        Ok(items) => (StatusCode::OK, Json(serde_json::json!({ "items": items }))).into_response(),
        Err(e) => e.into(),
    }
}

async fn create_credential(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(input): Json<CredentialInput>,
) -> Response {
    match state
        .servers
        .create_scoped_credential(user.user_id, id, &input.name)
        .await
    {
        Ok(created) => (StatusCode::CREATED, Json(created)).into_response(),
        Err(e) => e.into(),
    }
}

async fn revoke_credential(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, credential_id)): Path<(Uuid, Uuid)>,
) -> Response {
    match state
        .servers
        .revoke_scoped_credential(user.user_id, id, credential_id)
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into(),
    }
}
