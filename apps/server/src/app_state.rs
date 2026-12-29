//! Application state shared by all routers.

use std::sync::Arc;

use crate::platform::db::Db;

use crate::config::Config;
use crate::modules::identity::infrastructure::oidc::{LazyOidc, OidcSettings};
use crate::modules::identity::interfaces::AuthUser;
use crate::platform::Metrics;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub pool: Db,
    pub metrics: Arc<Metrics>,
    /// Identity service (sessions, OIDC flow) shared by all modules.
    pub identity: Arc<crate::modules::identity::application::IdentityService>,
    /// Provider credential encryption + gateway credentials.
    pub gateway_credentials: Arc<crate::modules::credentials::GatewayCredentialService>,
    /// MCP connections domain service.
    pub connections: Arc<crate::modules::connections::application::ConnectionsService>,
    /// Builtin jev tools (TypeSafe-backed), served for builtin://jev connections.
    pub jev: Arc<crate::modules::jev::JevProvider>,
    /// Gateway runtime (sessions, rate limiting) for /mcp.
    pub core: Arc<crate::modules::gateway::GatewayCore>,
    /// Per-IP limiter guarding the auth/registration endpoints.
    pub auth_limiter: Arc<crate::platform::ratelimit::RateLimiter>,
    /// Whoever sends a request without signing in: the one user of a standalone
    /// server (ADR-0012). Not compiled into the hosted server.
    #[cfg(feature = "standalone")]
    pub local_user: Option<AuthUser>,
}

impl AppState {
    /// Wires every service. The database must be migrated already.
    pub fn build(cfg: Config, pool: Db) -> Self {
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
        let identity = Arc::new(crate::modules::identity::application::IdentityService::new(
            pool.clone(),
            lazy_oidc,
            cfg.session_ttl,
            cfg.browser_base_url.clone(),
        ));

        // Credential encryption requires the external master key (AES-256-GCM).
        let encryption = Arc::new(
        crate::modules::credentials::CredentialEncryption::from_config(&cfg.encryption)
            .unwrap_or_else(|e| {
                tracing::warn!(
                    error = %e,
                    "credential encryption unavailable (connections with secrets cannot be used)"
                );
                // A placeholder that fails loudly on first credential use; never
                // silently accepts writes with a stray key.
                crate::modules::credentials::CredentialEncryption::disabled()
            }),
    );

        let metrics = Arc::new(crate::platform::Metrics::new());

        let ssrf_policy = crate::platform::ssrf::SsrfPolicy {
            allow_private_networks: cfg.allow_private_networks,
        };
        let upstream = Arc::new(
            crate::modules::connections::infrastructure::mcp_client::UpstreamManager::new(
                ssrf_policy,
                metrics.clone(),
            ),
        );

        let gateway_credentials = Arc::new(
            crate::modules::credentials::GatewayCredentialService::new(pool.clone()),
        );
        let jev = Arc::new(crate::modules::jev::JevProvider::from_config(&cfg));
        let connections = Arc::new(
            crate::modules::connections::application::ConnectionsService::new(
                pool.clone(),
                upstream,
                ssrf_policy,
                encryption,
                cfg.browser_base_url.clone(),
                jev.clone(),
            ),
        );

        Self {
            config: Arc::new(cfg),
            pool,
            metrics,
            identity,
            gateway_credentials,
            connections,
            jev,
            core: Arc::new(crate::modules::gateway::GatewayCore::new()),
            auth_limiter: Arc::new(crate::platform::ratelimit::RateLimiter::per_minute(30)),
            #[cfg(feature = "standalone")]
            local_user: None,
        }
    }

    /// The user of a standalone server, `None` on a server with sign-in.
    pub fn local_user(&self) -> Option<&AuthUser> {
        #[cfg(feature = "standalone")]
        return self.local_user.as_ref();
        #[cfg(not(feature = "standalone"))]
        None
    }
}
