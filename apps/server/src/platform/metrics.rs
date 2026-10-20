//! Minimal Prometheus metrics (no external registry dependency).
//!
//! Cardinality rules (PLAN §15): labels are route templates (from the router's
//! `MatchedPath`, e.g. `/api/v1/connections/:id`), HTTP method, status class,
//! bounded tool namespaces (the sanitized connection slug — never the raw tool
//! name, connection id, or call arguments), and bounded error kinds.
//! Never raw user ids, connection ids, token values, or tool arguments.
//!
//! Metric names follow PLAN §Phase 7:
//! - `gateos_http_requests_total`
//! - `gateos_http_request_duration_seconds`
//! - `gateos_mcp_tool_calls_total`
//! - `gateos_mcp_tool_duration_seconds`
//! - `gateos_mcp_tool_errors_total`
//! - `gateos_mcp_connections_active`
//! - `gateos_mcp_upstream_requests_total`

use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::MatchedPath;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;
use dashmap::DashMap;

/// Duration buckets for the request/tool histograms (seconds).
const DURATION_BUCKETS: [f64; 10] = [0.005, 0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0];

/// Namespace used for tool-call metrics recorded before a connection (and
/// therefore a slug) is resolved; bounded like every other value.
pub const UNRESOLVED_NAMESPACE: &str = "unresolved";
/// Bounded namespace label for virtual-server-routed tool calls (ADR-0007);
/// the virtual server id/name must never become a metric label.
pub const VIRTUAL_NAMESPACE: &str = "virtual";

#[derive(Debug, Default)]
pub struct Metrics {
    http_requests_total: DashMap<String, AtomicU64>, // route | method | status class
    http_duration_sum: DashMap<String, AtomicU64>,   // route | method (millis)
    http_duration_bucket: DashMap<String, AtomicU64>, // route | method | bucket idx
    tool_calls_total: DashMap<String, AtomicU64>,    // namespace | outcome
    tool_duration_sum: DashMap<String, AtomicU64>,   // namespace (micros)
    tool_duration_bucket: DashMap<String, AtomicU64>, // namespace | bucket idx
    tool_errors_total: DashMap<String, AtomicU64>,   // namespace | error kind
    virtual_discoveries_total: DashMap<String, AtomicU64>, // outcome
    upstream_requests_total: DashMap<String, AtomicU64>, // outcome
    http_inflight: AtomicU64,
    connections_active: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolCallOutcome {
    Success,
    Error,
    Rejected,
}

impl ToolCallOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Error => "error",
            Self::Rejected => "rejected",
        }
    }
}

/// Bound outcome of the upstream MCP call (`gateos_mcp_upstream_requests_total`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamOutcome {
    Success,
    Error,
    Timeout,
}

impl UpstreamOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Error => "error",
            Self::Timeout => "timeout",
        }
    }
}

fn key(labels: &[&str]) -> String {
    let mut key = String::with_capacity(64);
    for (i, label) in labels.iter().enumerate() {
        if i > 0 {
            key.push('\u{1f}');
        }
        key.push_str(label);
    }
    key
}

/// Normalizes a label value into a bounded, safe series: at most 64 characters
/// of `[A-Za-z0-9_-]`. Anything else (ids encoded as names, unicode, arguments)
/// is collapsed to `_` and truncated, so label cardinality stays finite.
fn clean_label(value: &str) -> String {
    let mut out = String::with_capacity(value.len().min(64));
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
        if out.len() >= 64 {
            break;
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    if out.len() > 64 {
        out.truncate(64);
    }
    out
}

impl Metrics {
    pub fn new() -> Self {
        Self::default()
    }

    fn observe(&self, route: &str, method: &str, status: StatusCode, duration_secs: f64) {
        let status_class = match status.as_u16() {
            200..=299 => "2xx",
            300..=399 => "3xx",
            400..=499 => "4xx",
            500..=599 => "5xx",
            _ => "other",
        };
        let counts_key = key(&[route, method, status_class]);
        self.http_requests_total
            .entry(counts_key)
            .or_default()
            .fetch_add(1, Ordering::Relaxed);

        let sum_millis = (duration_secs * 1000.0) as u64;
        self.http_duration_sum
            .entry(key(&[route, method]))
            .or_default()
            .fetch_add(sum_millis, Ordering::Relaxed);

        for (idx, bucket) in DURATION_BUCKETS.iter().enumerate() {
            if duration_secs <= *bucket {
                self.http_duration_bucket
                    .entry(key(&[route, method, &idx.to_string()]))
                    .or_default()
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Tool-call counter for calls rejected before a connection (and its slug)
    /// was resolved — the namespace is fixed to `unresolved`.
    pub fn record_tool_call(&self, outcome: ToolCallOutcome) {
        self.record_tool_call_in(UNRESOLVED_NAMESPACE, outcome);
    }

    /// Tool-call counter with a bounded namespace label (the sanitized
    /// connection slug of the resolved tool; never the raw upstream tool name).
    pub fn record_tool_call_in(&self, namespace: &str, outcome: ToolCallOutcome) {
        self.tool_calls_total
            .entry(key(&[&clean_label(namespace), outcome.as_str()]))
            .or_default()
            .fetch_add(1, Ordering::Relaxed);
    }

    /// Observes the wall-clock duration of an executed tool call.
    pub fn observe_tool_duration(&self, namespace: &str, duration_secs: f64) {
        let ns = clean_label(namespace);
        let sum_micros = (duration_secs * 1_000_000.0) as u64;
        self.tool_duration_sum
            .entry(key(&[&ns]))
            .or_default()
            .fetch_add(sum_micros, Ordering::Relaxed);
        for (idx, bucket) in DURATION_BUCKETS.iter().enumerate() {
            if duration_secs <= *bucket {
                self.tool_duration_bucket
                    .entry(key(&[&ns, &idx.to_string()]))
                    .or_default()
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Tool-error counter with a bounded error-kind label (`invalid_params`,
    /// `unknown_tool`, `resolution_failed`, `upstream_connect`,
    /// `upstream_timeout`, `upstream_call`, `internal`, ...). Free-form error
    /// messages are intentionally never used as labels.
    pub fn record_tool_error(&self, namespace: &str, error_kind: &str) {
        self.tool_errors_total
            .entry(key(&[&clean_label(namespace), &clean_label(error_kind)]))
            .or_default()
            .fetch_add(1, Ordering::Relaxed);
    }

    /// Upstream MCP request counter (outcome-bounded only).
    pub fn record_upstream_request(&self, outcome: UpstreamOutcome) {
        self.upstream_requests_total
            .entry(key(&[outcome.as_str()]))
            .or_default()
            .fetch_add(1, Ordering::Relaxed);
    }

    /// Sets the number of live cached upstream MCP sessions.
    pub fn set_connections_active(&self, count: usize) {
        self.connections_active
            .store(count as u64, Ordering::Relaxed);
    }

    /// Counts a virtual-server discovery request (`allowed|error`). Bounded
    /// outcome labels only; server ids/names never appear.
    pub fn record_virtual_discovery(&self, outcome: &str) {
        self.virtual_discoveries_total
            .entry(clean_label(outcome))
            .or_default()
            .fetch_add(1, Ordering::Relaxed);
    }

    /// Renders the Prometheus text exposition format.
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(4_096);
        out.push_str("# TYPE gateos_http_requests_total counter\n");
        out.push_str("# TYPE gateos_http_request_duration_seconds histogram\n");
        out.push_str("# TYPE gateos_http_requests_inflight gauge\n");
        out.push_str("# TYPE gateos_mcp_tool_calls_total counter\n");
        out.push_str("# TYPE gateos_mcp_tool_duration_seconds histogram\n");
        out.push_str("# TYPE gateos_mcp_tool_errors_total counter\n");
        out.push_str("# TYPE gateos_mcp_connections_active gauge\n");
        out.push_str("# TYPE gateos_mcp_virtual_discoveries_total counter\n");
        out.push_str("# TYPE gateos_mcp_upstream_requests_total counter\n");

        let inflight = self.http_inflight.load(Ordering::Relaxed);
        out.push_str(&format!("gateos_http_requests_inflight {inflight}\n"));

        let connections_active = self.connections_active.load(Ordering::Relaxed);
        out.push_str(&format!(
            "gateos_mcp_connections_active {connections_active}\n"
        ));

        for entry in &self.http_requests_total {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            let parts: Vec<&str> = k.split('\u{1f}').collect();
            if let [route, method, class] = parts[..] {
                out.push_str(&format!(
                    "gateos_http_requests_total{{route=\"{route}\",method=\"{method}\",status_class=\"{class}\"}} {v}\n"
                ));
            }
        }
        for entry in &self.tool_calls_total {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            let parts: Vec<&str> = k.split('\u{1f}').collect();
            if let [namespace, outcome] = parts[..] {
                out.push_str(&format!(
                    "gateos_mcp_tool_calls_total{{tool_namespace=\"{namespace}\",outcome=\"{outcome}\"}} {v}\n"
                ));
            }
        }
        for entry in &self.tool_errors_total {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            let parts: Vec<&str> = k.split('\u{1f}').collect();
            if let [namespace, kind] = parts[..] {
                out.push_str(&format!(
                    "gateos_mcp_tool_errors_total{{tool_namespace=\"{namespace}\",error_kind=\"{kind}\"}} {v}\n"
                ));
            }
        }
        for entry in &self.upstream_requests_total {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            out.push_str(&format!(
                "gateos_mcp_upstream_requests_total{{outcome=\"{k}\"}} {v}\n"
            ));
        }
        for entry in &self.virtual_discoveries_total {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            out.push_str(&format!(
                "gateos_mcp_virtual_discoveries_total{{outcome=\"{k}\"}} {v}\n"
            ));
        }

        // HTTP duration: sum per (route, method), then cumulative buckets.
        for entry in &self.http_duration_sum {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            let parts: Vec<&str> = k.split('\u{1f}').collect();
            if let [route, method] = parts[..] {
                out.push_str(&format!(
                    "gateos_http_request_duration_seconds_sum{{route=\"{route}\",method=\"{method}\"}} {:.3}\n",
                    v as f64 / 1000.0
                ));
            }
        }
        out.push_str(&self.render_histogram(
            &self.http_duration_bucket,
            "gateos_http_request_duration_seconds_bucket",
            &[],
        ));
        // Tool duration: sum per namespace, then cumulative buckets.
        for entry in &self.tool_duration_sum {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            let parts: Vec<&str> = k.split('\u{1f}').collect();
            if let [namespace] = parts[..] {
                out.push_str(&format!(
                    "gateos_mcp_tool_duration_seconds_sum{{tool_namespace=\"{namespace}\"}} {:.6}\n",
                    v as f64 / 1_000_000.0
                ));
            }
        }
        out.push_str(&self.render_histogram(
            &self.tool_duration_bucket,
            "gateos_mcp_tool_duration_seconds_bucket",
            &["tool_namespace"],
        ));
        out
    }

    /// Renders cumulative buckets for one histogram family. The map is keyed
    /// `base labels | bucket idx`; `base_labels` controls which keys the
    /// series carries (e.g. `tool_namespace` for the tool histogram).
    fn render_histogram(
        &self,
        map: &DashMap<String, AtomicU64>,
        metric: &str,
        base_labels: &[&str],
    ) -> String {
        // Aggregation shape keyed by the base labels (without bucket idx).
        match base_labels {
            [] => {
                let mut out = String::new();
                let mut per_pair: std::collections::HashMap<
                    (String, String),
                    [u64; DURATION_BUCKETS.len()],
                > = std::collections::HashMap::new();
                for entry in map {
                    let parts: Vec<&str> = entry.key().split('\u{1f}').collect();
                    if let [route, method, idx] = parts[..]
                        && let Ok(i) = idx.parse::<usize>()
                        && i < DURATION_BUCKETS.len()
                    {
                        let counts = per_pair
                            .entry((route.to_string(), method.to_string()))
                            .or_default();
                        counts[i] = entry.value().load(Ordering::Relaxed);
                    }
                }
                let mut pairs: Vec<_> = per_pair.into_iter().collect();
                pairs.sort();
                for ((route, method), counts) in pairs {
                    let mut cumulative = 0u64;
                    for (i, bucket) in DURATION_BUCKETS.iter().enumerate() {
                        cumulative = counts[i].max(cumulative);
                        out.push_str(&format!(
                            "{metric}{{route=\"{route}\",method=\"{method}\",le=\"{bucket}\"}} {cumulative}\n"
                        ));
                    }
                    out.push_str(&format!(
                        "{metric}{{route=\"{route}\",method=\"{method}\",le=\"+Inf\"}} {cumulative}\n"
                    ));
                }
                out
            }
            _ => {
                let mut out = String::new();
                let mut per_ns: std::collections::HashMap<String, [u64; DURATION_BUCKETS.len()]> =
                    std::collections::HashMap::new();
                for entry in map {
                    let parts: Vec<&str> = entry.key().split('\u{1f}').collect();
                    if let [namespace, idx] = parts[..]
                        && let Ok(i) = idx.parse::<usize>()
                        && i < DURATION_BUCKETS.len()
                    {
                        let counts = per_ns.entry(namespace.to_string()).or_default();
                        counts[i] = entry.value().load(Ordering::Relaxed);
                    }
                }
                let mut namespaces: Vec<_> = per_ns.into_iter().collect();
                namespaces.sort();
                for (namespace, counts) in namespaces {
                    let mut cumulative = 0u64;
                    for (i, bucket) in DURATION_BUCKETS.iter().enumerate() {
                        cumulative = counts[i].max(cumulative);
                        out.push_str(&format!(
                            "{metric}{{tool_namespace=\"{namespace}\",le=\"{bucket}\"}} {cumulative}\n"
                        ));
                    }
                    out.push_str(&format!(
                        "{metric}{{tool_namespace=\"{namespace}\",le=\"+Inf\"}} {cumulative}\n"
                    ));
                }
                out
            }
        }
    }
}

/// Axum middleware instrumenting every request with bounded-cardinality labels.
/// Also opens the root `http.request` span so OTLP exports (when configured)
/// carry the route/method context into nested gateway and upstream spans.
pub async fn instrument(
    axum::extract::State(metrics): axum::extract::State<std::sync::Arc<Metrics>>,
    path: Option<MatchedPath>,
    request: Request,
    next: Next,
) -> Response {
    let route = path
        .as_ref()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "unmatched".to_string());
    let method = request.method().to_string();

    let span = tracing::info_span!(
        "http.request",
        route = %route,
        method = %method,
        status_class = tracing::field::Empty,
    );
    let _guard = span.enter();

    metrics.http_inflight.fetch_add(1, Ordering::Relaxed);
    let started = std::time::Instant::now();
    let response = next.run(request).await;
    let elapsed = started.elapsed().as_secs_f64();
    metrics.http_inflight.fetch_sub(1, Ordering::Relaxed);

    let status = response.status();
    metrics.observe(&route, &method, status, elapsed);
    span.record("status_class", status_class_label(status));
    tracing::debug!(route = %route, method = %method, status = status.as_u16(), duration_ms = elapsed * 1000.0, "request");
    response
}

fn status_class_label(status: StatusCode) -> &'static str {
    match status.as_u16() {
        200..=299 => "2xx",
        300..=399 => "3xx",
        400..=499 => "4xx",
        500..=599 => "5xx",
        _ => "other",
    }
}

// NOTE: The request middleware never records credential/session attributes on
// a span; this invariant is asserted by the telemetry span tests.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_planned_metric_names() {
        let m = Metrics::new();
        m.observe("/api/v1/connections/:id", "GET", StatusCode::OK, 0.02);
        m.record_tool_call(ToolCallOutcome::Success);
        let text = m.render();
        for name in [
            "gateos_http_requests_total",
            "gateos_http_request_duration_seconds",
            "gateos_mcp_tool_calls_total",
            "gateos_mcp_tool_duration_seconds",
            "gateos_mcp_tool_errors_total",
            "gateos_mcp_connections_active",
            "gateos_mcp_upstream_requests_total",
        ] {
            assert!(
                text.contains(&format!("# TYPE {name} ")),
                "missing {name} in rendered output"
            );
        }
        assert!(
            text.contains("gateos_http_requests_total{route=\"/api/v1/connections/:id\",method=\"GET\",status_class=\"2xx\"} 1")
        );
        assert!(text.contains("gateos_http_request_duration_seconds_bucket{route=\"/api/v1/connections/:id\",method=\"GET\",le=\"0.05\"} 1"));
        assert!(text.contains(
            "gateos_mcp_tool_calls_total{tool_namespace=\"unresolved\",outcome=\"success\"} 1"
        ));
        assert!(text.contains("gateos_http_requests_inflight 0"));
    }

    #[test]
    fn histogram_buckets_are_cumulative() {
        let m = Metrics::new();
        m.observe("/", "GET", StatusCode::OK, 0.2);
        let text = m.render();
        // 0.2s falls in the 0.25 bucket; smaller buckets stay at 0
        assert!(text.contains("le=\"0.1\"} 0"));
        assert!(text.contains("le=\"0.25\"} 1"));
        assert!(text.contains("le=\"+Inf\"} 1"));
    }

    #[test]
    fn tool_metrics_use_bounded_namespace_labels() {
        let m = Metrics::new();
        // A hostile "namespace" (upstream tool name, arguments, unicode, ids)
        // is collapsed and truncated so label cardinality stays bounded.
        let hostile = "some_connection__search + \u{1f680} with-arguments"; // > 64 & non-conforming
        m.record_tool_call_in(hostile, ToolCallOutcome::Error);
        m.observe_tool_duration(hostile, 0.4);
        m.record_tool_error(hostile, "upstream_timeout");
        let text = m.render();
        assert!(text.contains(
            "gateos_mcp_tool_calls_total{tool_namespace=\"some_connection__search_____with-arguments\""
        ));
        assert!(text.contains("gateos_mcp_tool_errors_total{tool_namespace=\"some_connection__search_____with-arguments\",error_kind=\"upstream_timeout\"} 1"));
        assert!(text.contains("# TYPE gateos_mcp_tool_duration_seconds histogram"));
        assert!(text.contains("gateos_mcp_tool_duration_seconds_bucket{tool_namespace=\"some_connection__search_____with-arguments\",le=\"0.5\"} 1"));
        assert!(!text.contains("\u{1f680}"));
    }

    #[test]
    fn upstream_and_active_connections_render_bounded() {
        let m = Metrics::new();
        m.record_upstream_request(UpstreamOutcome::Timeout);
        m.record_upstream_request(UpstreamOutcome::Success);
        m.set_connections_active(7);
        let text = m.render();
        assert!(
            text.contains("gateos_mcp_upstream_requests_total{outcome=\"timeout\"} 1")
                && text.contains("gateos_mcp_upstream_requests_total{outcome=\"success\"} 1")
        );
        assert!(text.contains("gateos_mcp_connections_active 7"));
    }
}
