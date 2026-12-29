//! Application state shared by all routers.

use std::sync::Arc;

use crate::platform::db::Db;

use crate::config::Config;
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
}
