//! All integration tests in one program: each file on its own would link the whole server again.

mod cli_login;
mod client_oauth;
mod common;
mod default_features;
mod gateway_protocol;
mod jev_gateway;
mod jev_provider;
mod live_provider_smoke;
mod provider_oauth;
#[cfg(feature = "standalone")]
mod standalone;
mod tenant_isolation;
