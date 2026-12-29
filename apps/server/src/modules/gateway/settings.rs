//! Per-user gateway settings (ADR-0009): how /mcp exposes the caller's tools.

use crate::platform::db::{self, Db};
use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::app_state::AppState;
use crate::modules::identity::interfaces::AuthUser;
use crate::platform::ApiError;

/// How tools/list presents the caller's catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolExposure {
    /// Every tool of every enabled connection.
    Full,
    /// Only the gateway meta tools (search + call proxy).
    Search,
    /// Search + run a program that calls the tools (ADR-0010).
    Code,
}

impl ToolExposure {
    fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Search => "search",
            Self::Code => "code",
        }
    }

    fn parse(raw: &str) -> Self {
        match raw {
            "search" => Self::Search,
            "code" => Self::Code,
            _ => Self::Full,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GatewaySettings {
    pub tool_exposure: ToolExposure,
}

/// The caller's exposure mode. An unknown user reads as `Full`, the
/// pre-ADR-0009 behavior.
pub async fn tool_exposure(pool: &Db, user_id: Uuid) -> Result<ToolExposure, sqlx::Error> {
    let raw: Option<String> = db::query_scalar("SELECT tool_exposure FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    Ok(raw
        .as_deref()
        .map_or(ToolExposure::Full, ToolExposure::parse))
}

async fn set_tool_exposure(
    pool: &Db,
    user_id: Uuid,
    exposure: ToolExposure,
) -> Result<(), sqlx::Error> {
    db::query("UPDATE users SET tool_exposure = $2, updated_at = now() WHERE id = $1")
        .bind(user_id)
        .bind(exposure.as_str())
        .execute(pool)
        .await?;
    Ok(())
}

/// GET /api/v1/me/gateway-settings
pub async fn get_settings(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<GatewaySettings>, ApiError> {
    let tool_exposure = tool_exposure(&state.pool, user.user_id).await?;
    Ok(Json(GatewaySettings { tool_exposure }))
}

/// PUT /api/v1/me/gateway-settings
pub async fn put_settings(
    State(state): State<AppState>,
    user: AuthUser,
    Json(req): Json<GatewaySettings>,
) -> Result<Json<GatewaySettings>, ApiError> {
    set_tool_exposure(&state.pool, user.user_id, req.tool_exposure).await?;
    crate::modules::audit::record(
        &state.pool,
        Some(user.user_id),
        "gateway_settings.updated",
        None,
        None,
        serde_json::json!({ "tool_exposure": req.tool_exposure.as_str() }),
    )
    .await;
    Ok(Json(req))
}
