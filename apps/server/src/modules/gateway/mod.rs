//! MCP gateway runtime (server role toward AI clients).
//!
//! Protocol surface (ADR-0003): initialize-based Streamable HTTP.
//! Supported versions: 2025-03-26, 2025-06-18, 2025-11-25.
//! 2026-07-28-era clients negotiate down per the spec's server-validation rule.

pub mod clientauth;
pub mod handler;
pub mod interfaces;
pub mod jsonrpc;
pub mod oauth_server;
pub mod sessions;

use std::sync::Arc;

/// Shared runtime for the /mcp endpoint.
pub struct GatewayCore {
    pub sessions: sessions::SessionRegistry,
    pub rate_limiter: crate::platform::ratelimit::RateLimiter,
}

impl Default for GatewayCore {
    fn default() -> Self {
        Self::new()
    }
}

impl GatewayCore {
    pub fn new() -> Self {
        Self {
            sessions: sessions::SessionRegistry::new(),
            // MCP POST rate: 60/minute per gateway credential.
            rate_limiter: crate::platform::ratelimit::RateLimiter::per_minute(60),
        }
    }
}

pub type SharedCore = Arc<GatewayCore>;
