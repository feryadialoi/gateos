//! Tracing initialization with structured, env-filtered logs plus optional
//! OpenTelemetry OTLP trace export.
//!
//! Formats: compact text (default) or JSON for machine-parseable deployments.
//! Traces, metrics and audit logs must never contain secrets, tokens,
//! authorization headers, session ids, or tool arguments (PLAN §7.1/§15); spans
//! carry bounded attributes only (route, method, status class, tool namespace).
//!
//! OTLP is enabled exclusively when `STEIN_GATE_OTEL_EXPORTER_OTLP_ENDPOINT` is
//! set (e.g. `http://localhost:4317`). When unset, no exporter is built, no
//! background exporter task runs, and behavior is identical to the previous
//! subscriber-only setup. Protocol: OTLP/gRPC via tonic (ADR-0006).

use opentelemetry_otlp::WithExportConfig as _;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, fmt};

/// Environment variable that gates OTLP trace export.
pub const OTLP_ENDPOINT_ENV: &str = "STEIN_GATE_OTEL_EXPORTER_OTLP_ENDPOINT";

/// Keeps the tracer provider alive for the process lifetime and flushes
/// buffered spans on shutdown.
pub struct TelemetryGuard {
    provider: Option<opentelemetry_sdk::trace::SdkTracerProvider>,
}

impl TelemetryGuard {
    fn disabled() -> Self {
        Self { provider: None }
    }

    /// Best-effort flush of buffered spans (batch exporter).
    pub fn flush(&self) {
        if let Some(provider) = &self.provider
            && let Err(e) = provider.force_flush()
        {
            tracing::warn!(error = %e, "otel span flush failed");
        }
    }
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Initializes the global subscriber. Returns a guard that must be held for
/// the process lifetime (flushes span state on shutdown).
pub fn init(log_level: &str, log_format: &str) -> TelemetryGuard {
    let json_format = log_format.eq_ignore_ascii_case("json");
    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(log_level))
        .unwrap_or_else(|_| EnvFilter::new("info"));

    // Redaction default: writing raw secret values into logs is a bug, not a
    // config issue; modules are expected to log identifiers only.
    let registry = tracing_subscriber::registry().with(filter);
    if let Some(provider) = otlp_provider() {
        let otel_layer = tracing_opentelemetry::layer().with_tracer(
            opentelemetry::trace::TracerProvider::tracer(&provider, "stein-gate-server"),
        );
        if json_format {
            registry
                .with(otel_layer)
                .with(
                    fmt::layer()
                        .with_target(false)
                        .with_thread_ids(false)
                        .with_file(false)
                        .json()
                        .flatten_event(true),
                )
                .init();
        } else {
            registry
                .with(otel_layer)
                .with(
                    fmt::layer()
                        .with_target(false)
                        .with_thread_ids(false)
                        .with_file(false)
                        .compact(),
                )
                .init();
        }
        TelemetryGuard {
            provider: Some(provider),
        }
    } else {
        if json_format {
            registry
                .with(
                    fmt::layer()
                        .with_target(false)
                        .with_thread_ids(false)
                        .with_file(false)
                        .json()
                        .flatten_event(true),
                )
                .init();
        } else {
            registry
                .with(
                    fmt::layer()
                        .with_target(false)
                        .with_thread_ids(false)
                        .with_file(false)
                        .compact(),
                )
                .init();
        }
        TelemetryGuard::disabled()
    }
}

/// Builds the tracer provider when the OTLP endpoint env var is configured;
/// `None` keeps telemetry overhead at zero.
fn otlp_provider() -> Option<opentelemetry_sdk::trace::SdkTracerProvider> {
    let endpoint = std::env::var(OTLP_ENDPOINT_ENV)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())?;

    let exporter = match opentelemetry_otlp::SpanExporter::builder()
        .with_tonic()
        .with_endpoint(endpoint)
        .build()
    {
        Ok(exporter) => exporter,
        Err(e) => {
            // Tracing must not take the service down over a bad collector URL.
            eprintln!("otel exporter init failed (continuing without traces): {e}");
            return None;
        }
    };
    // (WithExportConfig trait provides with_endpoint)

    let provider = opentelemetry_sdk::trace::SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .with_resource(
            opentelemetry_sdk::Resource::builder_empty()
                .with_service_name("stein-gate")
                .build(),
        )
        .build();

    Some(provider)
}

/// Span opened per gateway tool execution. Attributes are bounded by
/// construction: only the sanitized tool namespace (connection slug), the
/// upstream tool name, and the call outcome — never credentials, session ids,
/// or tool arguments.
pub fn tool_execution_span(tool_namespace: &str, tool_name: &str) -> tracing::Span {
    tracing::info_span!(
        "mcp.tool_execution",
        tool_namespace = %tool_namespace,
        tool = %tool_name,
        outcome = tracing::field::Empty,
        error_kind = tracing::field::Empty,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Initializes a test-only subscriber whose OTel layer exports spans into
    /// an in-memory exporter, records, then flushes; returns exported spans.
    fn exported_spans(record: impl FnOnce()) -> Vec<opentelemetry_sdk::trace::SpanData> {
        let (exporter, mut rx, _shutdown) = opentelemetry_sdk::testing::trace::new_test_exporter();
        let provider = opentelemetry_sdk::trace::SdkTracerProvider::builder()
            .with_simple_exporter(exporter)
            .build();
        let tracer = opentelemetry::trace::TracerProvider::tracer(&provider, "test");
        let subscriber =
            tracing_subscriber::registry().with(tracing_opentelemetry::layer().with_tracer(tracer));
        let _guard = subscriber.set_default();
        record();
        provider.force_flush().expect("flush");
        provider.shutdown().expect("shutdown");
        let mut spans = Vec::new();
        while let Ok(span) = rx.try_recv() {
            spans.push(span);
        }
        spans
    }

    fn attribute_names(span: &opentelemetry_sdk::trace::SpanData) -> Vec<String> {
        span.attributes
            .iter()
            .map(|kv: &opentelemetry::KeyValue| kv.key.as_str().to_string())
            .collect()
    }

    #[test]
    fn tool_execution_span_carries_no_sensitive_attributes() {
        let spans = exported_spans(|| {
            let span = tool_execution_span("notion", "notion__search");
            // The handler never records credentials, session ids, or tool
            // arguments on this span; only the bounded fields exist.
            drop(span);
        });
        assert_eq!(spans.len(), 1);
        let names = attribute_names(&spans[0]);
        for name in &names {
            assert!(
                !name.contains("argument")
                    && !name.contains("bearer")
                    && !name.contains("authorization")
                    && !name.contains("session")
                    && !name.contains("token"),
                "sensitive attribute leaked into span: {name}"
            );
        }
        assert!(names.contains(&"tool_namespace".to_string()));
        assert!(names.contains(&"tool".to_string()));
    }

    #[test]
    fn tool_span_records_only_bounded_outcome() {
        // Simulates the handler flow: record the (bounded) outcome only.
        let spans = exported_spans(|| {
            let span = tool_execution_span("notion", "notion__search");
            let guard = span.enter();
            span.record("outcome", "success");
            drop(guard);
            drop(span);
        });
        assert!(!spans.is_empty());
        let names = attribute_names(&spans[0]);
        assert!(names.contains(&"outcome".to_string()));
        assert!(names.iter().all(|n| *n != "arguments"));
    }
}
