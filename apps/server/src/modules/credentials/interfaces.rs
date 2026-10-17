//! Gateway credential HTTP interface: create/list/revoke MCP client tokens.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::modules::identity::interfaces::AuthUser;
use crate::platform::ApiError;

#[derive(Deserialize)]
pub struct CreateRequest {
    name: String,
    expires_at: Option<String>,
}

/// GET /api/v1/gateway/credentials — metadata only; tokens never travel again.
pub async fn list_credentials(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<serde_json::Value>, ApiError> {
    let items = state
        .gateway_credentials
        .list_for_owner(user.user_id)
        .await?;
    Ok(Json(serde_json::json!({ "items": items })))
}

/// POST /api/v1/gateway/credentials — returns the raw token exactly once.
pub async fn create_credential(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<CreateRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let expires_at = match req.expires_at.as_deref() {
        None => None,
        Some(raw) => Some(
            time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339)
                .map_err(|_| ApiError::validation("expires_at must be an RFC3339 timestamp"))?
                .replace_offset(time::UtcOffset::UTC),
        ),
    };

    let (credential, token) = state
        .gateway_credentials
        .create(user.user_id, &req.name, expires_at)
        .await?;

    crate::modules::audit::record(
        &state.pool,
        Some(user.user_id),
        "gateway_credential.created",
        Some("gateway_credential"),
        Some(credential.id),
        serde_json::json!({ "name": credential.name }),
    )
    .await;

    let mut body =
        serde_json::to_value(&credential).map_err(|e| ApiError::internal(e.to_string()))?;
    if let serde_json::Value::Object(map) = &mut body {
        map.insert("token".to_string(), serde_json::Value::String(token));
    }
    Ok((StatusCode::CREATED, Json(body)))
}

/// DELETE /api/v1/gateway/credentials/{id} — revoke.
pub async fn revoke_credential(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let revoked = state.gateway_credentials.revoke(user.user_id, id).await?;
    if revoked {
        crate::modules::audit::record(
            &state.pool,
            Some(user.user_id),
            "gateway_credential.revoked",
            Some("gateway_credential"),
            Some(id),
            serde_json::json!({}),
        )
        .await;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route(
            "/api/v1/gateway/credentials",
            axum::routing::get(list_credentials).post(create_credential),
        )
        .route(
            "/api/v1/gateway/credentials/{id}",
            axum::routing::delete(revoke_credential),
        )
}
