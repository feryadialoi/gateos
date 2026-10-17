//! Audit HTTP interface: owner-scoped activity feed.

use axum::Json;
use axum::extract::{Query, State};
use serde::Deserialize;

use crate::app_state::AppState;
use crate::modules::identity::interfaces::AuthUser;
use crate::platform::ApiError;

#[derive(Deserialize)]
pub struct ListActivityQuery {
    limit: Option<i64>,
    cursor: Option<String>,
}

/// GET /api/v1/activity — the caller's audit events, newest first.
pub async fn list_activity(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ListActivityQuery>,
) -> Result<Json<crate::modules::audit::ActivityPage>, ApiError> {
    let limit = q.limit.unwrap_or(50);

    let cursor = q.cursor.as_deref().map(|c| {
        time::OffsetDateTime::parse(c, &time::format_description::well_known::Rfc3339)
            .map(|dt| dt.replace_offset(time::UtcOffset::UTC))
            .map_err(|_| ApiError::validation("invalid cursor; expects RFC3339 timestamp"))
    });

    let (items, next_cursor) =
        crate::modules::audit::list_for_user(&state.pool, user.user_id, limit, cursor.transpose()?)
            .await?;

    Ok(Json(crate::modules::audit::ActivityPage {
        items,
        next_cursor,
    }))
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route("/api/v1/activity", axum::routing::get(list_activity))
}
