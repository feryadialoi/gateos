//! Tracing initialization with structured, env-filtered logs.
//!
//! Formats: compact text (default) or JSON for machine-parseable deployments.
//! Traces, metrics and audit logs must never contain secrets, tokens,
//! authorization headers, or tool arguments (PLAN §7.1/§15).

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, fmt};

/// `log_format`: "text" (default) or "json" (machine-parseable deployments).
pub fn init(log_level: &str, log_format: &str) {
    let json_format = log_format.eq_ignore_ascii_case("json");
    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(log_level))
        .unwrap_or_else(|_| EnvFilter::new("info"));

    // Redaction default: writing raw secret values into logs is a bug, not a
    // config issue; modules are expected to log identifiers only.
    if json_format {
        let formatter = fmt::layer()
            .with_target(false)
            .with_thread_ids(false)
            .with_file(false)
            .json()
            .flatten_event(true);

        tracing_subscriber::registry()
            .with(filter)
            .with(formatter)
            .init();
    } else {
        let formatter = fmt::layer()
            .with_target(false)
            .with_thread_ids(false)
            .with_file(false)
            .compact();

        tracing_subscriber::registry()
            .with(filter)
            .with(formatter)
            .init();
    }
}
