//! Gateway HTTP interface: /mcp protocol endpoint wiring.

use axum::Router;
use tower_http::limit::RequestBodyLimitLayer;

use super::handler;
use crate::app_state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/mcp",
            axum::routing::post(handler::post_mcp)
                .get(handler::get_mcp)
                .delete(handler::delete_mcp),
        )
        // Response+request body cap for the protocol endpoint (security-model).
        .layer(RequestBodyLimitLayer::new(1024 * 1024))
}
