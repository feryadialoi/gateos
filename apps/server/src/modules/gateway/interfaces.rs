//! Gateway HTTP interface: /mcp protocol endpoint wiring.

use axum::Router;
use tower_http::limit::RequestBodyLimitLayer;

use super::handler;
use super::oauth_server;
use super::settings;
use crate::app_state::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/mcp",
            axum::routing::post(handler::post_mcp)
                .get(handler::get_mcp)
                .delete(handler::delete_mcp),
        )
        .route(
            "/.well-known/oauth-protected-resource",
            axum::routing::get(oauth_server::protected_resource_metadata),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            axum::routing::get(oauth_server::protected_resource_metadata),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            axum::routing::get(oauth_server::authorization_server_metadata),
        )
        .route(
            "/oauth/register",
            axum::routing::post(oauth_server::register),
        )
        .route(
            "/oauth/token",
            axum::routing::post(oauth_server::token_endpoint),
        )
        .route(
            "/auth/client-app/authorize",
            axum::routing::get(oauth_server::authorize),
        )
        .route(
            "/api/v1/client-apps/{id}",
            axum::routing::get(oauth_server::consent_info)
                .delete(oauth_server::revoke_connected_app),
        )
        .route(
            "/api/v1/client-apps/{id}/approve",
            axum::routing::post(oauth_server::approve),
        )
        .route(
            "/api/v1/me/gateway-settings",
            axum::routing::get(settings::get_settings).put(settings::put_settings),
        )
        .route(
            "/api/v1/client-apps",
            axum::routing::get(oauth_server::list_connected_apps),
        )
        // Response+request body cap for the protocol endpoint (security-model).
        .layer(RequestBodyLimitLayer::new(1024 * 1024))
}
