//! Tracing initialization with structured, env-filtered logs.
//!
//! Traces, metrics and audit logs must never contain secrets, tokens,
//! authorization headers, or tool arguments (PLAN §7.1/§15).

use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

pub fn init(log_level: &str) {
    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(log_level))
        .unwrap_or_else(|_| EnvFilter::new("info"));

    let fmt_layer = tracing_subscriber::fmt::layer()
        .with_target(false)
        .with_thread_ids(false)
        .compact()
        // Redaction default: writing raw secret values into logs is a bug, not a
        // config issue; modules are expected to log identifiers only.
        .with_file(false);

    tracing_subscriber::registry()
        .with(filter)
        .with(fmt_layer)
        .init();
}
