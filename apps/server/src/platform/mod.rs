//! Cross-cutting platform building blocks used by domain modules.

pub mod api_error;
pub mod crypto;
pub mod db;
pub mod metrics;
pub mod peer_ip;
pub mod ratelimit;
pub mod serde_time;
pub mod ssrf;
pub mod telemetry;

pub use api_error::ApiError;
pub use metrics::Metrics;
