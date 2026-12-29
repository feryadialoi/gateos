//! GateOS binary: config, telemetry, database bootstrap, HTTP server.

use gateos_server::app_state::AppState;
use gateos_server::{bootstrap, config::Config, platform};

#[tokio::main]
async fn main() {
    let cfg = match Config::load() {
        Ok(cfg) => cfg,
        Err(errors) => {
            eprintln!("configuration error: {errors}");
            std::process::exit(2);
        }
    };

    // OTLP guard must live for the whole process (flushes spans on shutdown).
    let _telemetry = platform::telemetry::init(&cfg.log_level, &cfg.log_format);
    tracing::info!(environment = cfg.environment.as_str(), "starting gateos");

    let pool = match platform::db::create_pool(&cfg.database_url).await {
        Ok(pool) => pool,
        Err(e) => {
            tracing::error!(error = %e, "failed to connect to PostgreSQL");
            std::process::exit(1);
        }
    };

    if let Err(e) = platform::db::run_migrations(&pool).await {
        tracing::error!(error = %e, "migrations failed");
        std::process::exit(1);
    }
    tracing::info!("migrations applied");

    let state = AppState::build(cfg, pool);
    let app = bootstrap::build_router(state.clone());
    let bind_addr = state.config.bind_addr.clone();

    let listener = match tokio::net::TcpListener::bind(&bind_addr).await {
        Ok(listener) => listener,
        Err(e) => {
            tracing::error!(error = %e, %bind_addr, "failed to bind");
            std::process::exit(1);
        }
    };
    tracing::info!(%bind_addr, "http server listening");

    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    );
    if let Err(e) = server
        .with_graceful_shutdown(bootstrap::shutdown_signal())
        .await
    {
        tracing::error!(error = %e, "http server error");
        std::process::exit(1);
    }
    tracing::info!("shutdown complete");
}
