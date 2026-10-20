//! Router assembly (health, readiness, metrics).

use axum::Router;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::app_state::AppState;

async fn healthz() -> &'static str {
    "ok"
}

async fn readyz(axum::extract::State(state): axum::extract::State<AppState>) -> StatusCode {
    match sqlx::query("SELECT 1").execute(&state.pool).await {
        Ok(_) => StatusCode::OK,
        Err(e) => {
            tracing::warn!(error = %e, "readiness check failed");
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

async fn metrics_endpoint(axum::extract::State(state): axum::extract::State<AppState>) -> Response {
    // DB-backed gauges are rendered at scrape time (no ids/labels: counts only).
    // Omit them on query failure rather than reporting a misleading zero.
    let mut body = state.metrics.render();
    if let Ok(active) =
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM virtual_servers WHERE status = 'active'")
            .fetch_one(&state.pool)
            .await
    {
        body.push_str("# TYPE gateos_virtual_servers_active gauge\n");
        body.push_str(&format!("gateos_virtual_servers_active {active}\n"));
    }
    if let Ok(stale) = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM virtual_server_mappings WHERE stale_reason IS NOT NULL",
    )
    .fetch_one(&state.pool)
    .await
    {
        body.push_str("# TYPE gateos_virtual_stale_mappings gauge\n");
        body.push_str(&format!("gateos_virtual_stale_mappings {stale}\n"));
    }
    (
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}

async fn fallback_404() -> Response {
    crate::platform::ApiError::not_found().into_response()
}

async fn security_headers(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        axum::http::header::X_FRAME_OPTIONS,
        axum::http::HeaderValue::from_static("DENY"),
    );
    headers.insert(
        axum::http::header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    response
}

pub fn build_router(state: AppState) -> Router {
    let instrument = axum::middleware::from_fn_with_state(
        state.metrics.clone(),
        crate::platform::metrics::instrument,
    );

    Router::new()
        .merge(crate::modules::identity::interfaces::routes())
        .merge(crate::modules::audit::interfaces::routes())
        .merge(crate::modules::connections::interfaces::routes())
        .merge(crate::modules::credentials::interfaces::routes())
        .merge(crate::modules::servers::interfaces::routes())
        .merge(crate::modules::gateway::interfaces::routes())
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/metrics", get(metrics_endpoint))
        .layer(axum::middleware::from_fn(security_headers))
        .layer(instrument)
        // JSON 404 keeps the contract's error shape consistent everywhere.
        .fallback(fallback_404)
        .with_state(state)
}
