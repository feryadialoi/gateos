//! Minimal Prometheus metrics (no external registry dependency).
//!
//! Cardinality rules (PLAN §15): labels are route templates (from the router's
//! `MatchedPath`, e.g. `/api/v1/connections/:id`), HTTP method, and status class.
//! Never raw user ids, connection ids, token values, or tool arguments.

use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::MatchedPath;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;
use dashmap::DashMap;

/// Duration buckets for the request histogram (seconds).
const DURATION_BUCKETS: [f64; 10] = [0.005, 0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0];

#[derive(Debug, Default)]
pub struct Metrics {
    requests_total: DashMap<String, AtomicU64>,
    duration_sum: DashMap<String, AtomicU64>,
    duration_bucket: DashMap<String, AtomicU64>,
    inflight: AtomicU64,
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

impl Metrics {
    pub fn new() -> Self {
        Self::default()
    }

    fn observe(&self, route: &str, method: &str, status: StatusCode, duration_secs: f64) {
        let status_class = match status.status_class() {
            Some(class) => format!("{class}xx"),
            None => "other".to_string(),
        };
        let counts_key = key(&[route, method, &status_class]);
        self.requests_total
            .entry(counts_key)
            .or_default()
            .fetch_add(1, Ordering::Relaxed);

        let sum_millis = (duration_secs * 1000.0) as u64;
        self.duration_sum
            .entry(key(&[route, method]))
            .or_default()
            .fetch_add(sum_millis, Ordering::Relaxed);

        for (idx, bucket) in DURATION_BUCKETS.iter().enumerate() {
            if duration_secs <= *bucket {
                self.duration_bucket
                    .entry(key(&[route, method, &idx.to_string()]))
                    .or_default()
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
        let _ = DURATION_BUCKETS;
    }

    pub fn record_tool_call(&self, outcome: ToolCallOutcome) {
        self.requests_total
            .entry(key(&["tool_call", outcome.as_str()]))
            .or_default()
            .fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_inflight(&self) {
        self.inflight.fetch_add(1, Ordering::Relaxed);
    }

    pub fn dec_inflight(&self) {
        self.inflight.fetch_sub(1, Ordering::Relaxed);
    }

    /// Renders the Prometheus text exposition format.
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(4_096);
        out.push_str("# TYPE stein_gate_http_requests_total counter\n");
        out.push_str("# TYPE stein_gate_http_request_duration_seconds histogram\n");
        out.push_str("# TYPE stein_gate_http_requests_inflight gauge\n");
        out.push_str("# TYPE stein_gate_mcp_tool_calls_total counter\n");

        let inflight = self.inflight.load(Ordering::Relaxed);
        out.push_str(&format!("stein_gate_http_requests_inflight {inflight}\n"));

        for entry in &self.requests_total {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            let parts: Vec<&str> = k.split('\u{1f}').collect();
            match parts.as_slice() {
                [route, method, class] => {
                    out.push_str(&format!(
                        "stein_gate_http_requests_total{{route=\"{route}\",method=\"{method}\",status_class=\"{class}\"}} {v}\n"
                    ));
                }
                ["tool_call", outcome] => {
                    out.push_str(&format!(
                        "stein_gate_mcp_tool_calls_total{{outcome=\"{outcome}\"}} {v}\n"
                    ));
                }
                _ => {}
            }
        }
        for entry in &self.duration_sum {
            let (k, v) = (entry.key(), entry.value().load(Ordering::Relaxed));
            let parts: Vec<&str> = k.split('\u{1f}').collect();
            if let [route, method] = parts[..] {
                let total_millis = v as f64;
                out.push_str(&format!(
                    "stein_gate_http_request_duration_seconds_sum{{route=\"{route}\",method=\"{method}\"}} {:.3}\n",
                    total_millis / 1000.0
                ));
            }
        }
        // Buckets per (route, method): gather base cumulative counts then render
        // an approximate histogram from the per-bucket keys.
        let mut per_pair: std::collections::HashMap<
            (String, String),
            [u64; DURATION_BUCKETS.len()],
        > = std::collections::HashMap::new();
        for entry in &self.duration_bucket {
            let k = entry.key();
            let parts: Vec<&str> = k.split('\u{1f}').collect();
            if let [route, method, idx] = parts[..]
                && let Ok(i) = idx.parse::<usize>()
                && i < DURATION_BUCKETS.len()
            {
                let entry_counts = per_pair
                    .entry((route.to_string(), method.to_string()))
                    .or_default();
                entry_counts[i] = entry.value().load(Ordering::Relaxed);
            }
        }
        for ((route, method), counts) in per_pair {
            let mut cumulative = 0u64;
            for (i, bucket) in DURATION_BUCKETS.iter().enumerate() {
                cumulative = counts[i].max(cumulative);
                out.push_str(&format!(
                    "stein_gate_http_request_duration_seconds_bucket{{route=\"{route}\",method=\"{method}\",le=\"{bucket}\"}} {cumulative}\n"
                ));
            }
            out.push_str(&format!(
                "stein_gate_http_request_duration_seconds_bucket{{route=\"{route}\",method=\"{method}\",le=\"+Inf\"}} {cumulative}\n"
            ));
        }
        out
    }
}

// Helper on StatusCode kept local to avoid the http crate version asymmetry.
trait StatusCodeExt {
    fn status_class(&self) -> Option<u16>;
}

impl StatusCodeExt for StatusCode {
    fn status_class(&self) -> Option<u16> {
        match self.as_u16() {
            200..=299 => Some(2),
            300..=399 => Some(3),
            400..=499 => Some(4),
            500..=599 => Some(5),
            _ => None,
        }
    }
}

/// Axum middleware instrumenting every request with bounded-cardinality labels.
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

    metrics.inc_inflight();
    let started = std::time::Instant::now();
    let response = next.run(request).await;
    let elapsed = started.elapsed().as_secs_f64();
    metrics.dec_inflight();

    let status = response.status();
    metrics.observe(&route, &method, status, elapsed);
    tracing::debug!(route = %route, method = %method, status = status.as_u16(), duration_ms = elapsed * 1000.0, "request");
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_counters_and_avoids_high_cardinality() {
        let m = Metrics::new();
        m.observe("/api/v1/connections/:id", "GET", StatusCode::OK, 0.02);
        m.record_tool_call(ToolCallOutcome::Success);

        let text = m.render();
        assert!(text.contains("stein_gate_http_requests_total{route=\"/api/v1/connections/:id\",method=\"GET\",status_class=\"2xx\"} 1"));
        assert!(text.contains("stein_gate_http_request_duration_seconds_bucket{route=\"/api/v1/connections/:id\",method=\"GET\",le=\"0.05\"} 1"));
        assert!(text.contains("stein_gate_mcp_tool_calls_total{outcome=\"success\"} 1"));
        assert!(text.contains("stein_gate_http_requests_inflight 0"));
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
}
