//! GateOS binary: config, telemetry, database bootstrap, HTTP server.

use std::sync::Arc;

use gateos_server::app_state::AppState;
use gateos_server::modules::identity::infrastructure::oidc::{LazyOidc, OidcSettings};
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

    // Identity module wiring (OIDC discovery is lazy on first sign-in so boot
    // never depends on the provider being reachable).
    let redirect_url = cfg
        .browser_base_url
        .join("/auth/google/callback")
        .expect("browser base url + static path")
        .to_string();

    let lazy_oidc = Arc::new(LazyOidc::new(OidcSettings {
        issuer: cfg.google.issuer.clone(),
        client_id: cfg.google.client_id.clone(),
        client_secret: cfg.google.client_secret.clone(),
        redirect_url,
    }));
    let identity = Arc::new(
        gateos_server::modules::identity::application::IdentityService::new(
            pool.clone(),
            lazy_oidc,
            cfg.session_ttl,
            cfg.browser_base_url.clone(),
        ),
    );

    // Credential encryption requires the external master key (AES-256-GCM).
    let encryption = Arc::new(
        gateos_server::modules::credentials::CredentialEncryption::from_config(&cfg.encryption)
            .unwrap_or_else(|e| {
                tracing::warn!(
                    error = %e,
                    "credential encryption unavailable (connections with secrets cannot be used)"
                );
                // A placeholder that fails loudly on first credential use; never
                // silently accepts writes with a stray key.
                gateos_server::modules::credentials::CredentialEncryption::disabled()
            }),
    );

    let metrics = Arc::new(platform::Metrics::new());

    let ssrf_policy = gateos_server::platform::ssrf::SsrfPolicy {
        allow_private_networks: cfg.allow_private_networks,
    };
    let upstream = Arc::new(
        gateos_server::modules::connections::infrastructure::mcp_client::UpstreamManager::new(
            ssrf_policy,
            metrics.clone(),
        ),
    );

    let gateway_credentials =
        Arc::new(gateos_server::modules::credentials::GatewayCredentialService::new(pool.clone()));
    let connections = Arc::new(
        gateos_server::modules::connections::application::ConnectionsService::new(
            pool.clone(),
            upstream,
            ssrf_policy,
            encryption,
            cfg.browser_base_url.clone(),
        ),
    );
    let servers = Arc::new(
        gateos_server::modules::servers::application::VirtualServersService::new(
            pool.clone(),
            connections.clone(),
            gateway_credentials.clone(),
            cfg.public_mcp_base_url.clone(),
        ),
    );

    let state = AppState {
        config: Arc::new(cfg),
        pool,
        metrics,
        identity,
        gateway_credentials,
        connections,
        servers,
        core: Arc::new(gateos_server::modules::gateway::GatewayCore::new()),
        auth_limiter: Arc::new(platform::ratelimit::RateLimiter::per_minute(30)),
    };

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
    if let Err(e) = server.with_graceful_shutdown(shutdown_signal()).await {
        tracing::error!(error = %e, "http server error");
        std::process::exit(1);
    }
    tracing::info!("shutdown complete");
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("install ctrl_c handler");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}
