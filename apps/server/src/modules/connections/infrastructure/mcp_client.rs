//! Upstream MCP client infrastructure.
//!
//! Owns cached rmcp client sessions per connection id (ADR-0005: rmcp for the
//! upstream role). All upstream URLs are validated through the SSRF policy
//! (endpoint-level + DNS-level) before a session is created.

use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use rmcp::model::CallToolResult;
use rmcp::model::ProtocolVersion;
use rmcp::service::{ClientLifecycleMode, RoleClient, RunningService, serve_client_with_lifecycle};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use tracing::Instrument as _;
use uuid::Uuid;

use crate::platform::metrics::{Metrics, UpstreamOutcome};
use crate::platform::ssrf::{PublicDnsResolver, SsrfPolicy};

pub type UpstreamClient = RunningService<RoleClient, ()>;

#[derive(Debug, thiserror::Error)]
pub enum UpstreamError {
    #[error("ssrf policy violation: {0}")]
    Ssrf(#[from] crate::platform::ssrf::SsrfError),
    #[error("{0}")]
    Other(String),
    #[error("upstream call timed out")]
    Timeout,
}

impl UpstreamError {
    pub fn as_message(&self) -> String {
        match self {
            UpstreamError::Ssrf(e) => format!("target blocked by policy: {e}"),
            UpstreamError::Other(e) => e.clone(),
            UpstreamError::Timeout => "upstream did not respond in time".into(),
        }
    }
}

const IDLE_TTL: Duration = Duration::from_secs(15 * 60);
const MAX_CACHED: usize = 128;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const CONTROL_TIMEOUT: Duration = Duration::from_secs(10);

pub struct UpstreamManager {
    cache: DashMap<Uuid, CachedUpstream>,
    policy: SsrfPolicy,
    global_permits: Arc<tokio::sync::Semaphore>,
    metrics: Arc<Metrics>,
}

/// Cached upstream session plus its cancellation token; `terminate` consumes
/// the entry and cancels the background session task.
struct CachedUpstream {
    service: Arc<UpstreamClient>,
    cancel_token: rmcp::service::RunningServiceCancellationToken,
    created_at: Instant,
}

impl CachedUpstream {
    fn terminate(self) {
        self.cancel_token.cancel();
    }
}

impl UpstreamManager {
    pub fn new(policy: SsrfPolicy, metrics: Arc<Metrics>) -> Self {
        Self {
            cache: DashMap::new(),
            policy,
            global_permits: Arc::new(tokio::sync::Semaphore::new(64)),
            metrics,
        }
    }

    /// Returns a live upstream client service for the connection, creating and
    /// initializing one if needed.
    pub async fn acquire(
        &self,
        connection_id: Uuid,
        server_url: &str,
        bearer_token: Option<String>,
    ) -> Result<Arc<UpstreamClient>, UpstreamError> {
        self.sweep();

        if let Some(cached) = self.cache.get(&connection_id) {
            return Ok(Arc::clone(&cached.service));
        }

        let service = Arc::new(self.connect(server_url, bearer_token).await?);
        let cancel_token = service.cancellation_token();

        // Cap the cache: evict expired/oldest first.
        let oldest = self
            .cache
            .iter()
            .min_by_key(|entry| entry.value().created_at)
            .map(|entry| *entry.key())
            .filter(|_| self.cache.len() >= MAX_CACHED);
        if let Some(oldest_id) = oldest
            && let Some((_, evicted)) = self.cache.remove(&oldest_id)
        {
            evicted.terminate();
        }
        self.cache.insert(
            connection_id,
            CachedUpstream {
                service: Arc::clone(&service),
                cancel_token,
                created_at: Instant::now(),
            },
        );
        self.metrics.set_connections_active(self.cache.len());
        Ok(service)
    }

    /// Drops and terminates a cached session (invalidation on update/delete).
    pub fn invalidate(&self, connection_id: Uuid) {
        if let Some((_, cached)) = self.cache.remove(&connection_id) {
            cached.terminate();
        }
        self.metrics.set_connections_active(self.cache.len());
    }

    pub fn invalidate_all(&self) {
        let ids: Vec<Uuid> = self.cache.iter().map(|e| *e.key()).collect();
        for id in ids {
            self.invalidate(id);
        }
        self.metrics.set_connections_active(self.cache.len());
    }

    /// Creates a fresh client session without touching the cache (probes/tests).
    pub async fn probe(
        &self,
        server_url: &str,
        bearer_token: Option<String>,
    ) -> Result<Arc<UpstreamClient>, UpstreamError> {
        Ok(Arc::new(self.connect(server_url, bearer_token).await?))
    }

    /// Runs a tool call against an upstream with a hard timeout, carrying the
    /// global concurrency permit for its duration.
    pub async fn call_tool(
        &self,
        service: &Arc<UpstreamClient>,
        tool_name: &str,
        arguments: Option<serde_json::Map<String, serde_json::Value>>,
    ) -> Result<CallToolResult, UpstreamError> {
        let permit = self
            .global_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| UpstreamError::Other(e.to_string()));

        let params: rmcp::model::CallToolRequestParams =
            serde_json::from_value(serde_json::json!({
                "name": tool_name,
                "arguments": arguments
            }))
            .map_err(|e| UpstreamError::Other(format!("invalid tool arguments: {e}")))?;

        let future = service.call_tool(params);
        let _permit = permit;
        let span = tracing::info_span!(
            "mcp.upstream_call",
            tool = %tool_name,
            // No arguments, tokens, or session attributes here — the span only
            // carries the upstream tool name and the bounded outcome.
        );
        let result = tokio::time::timeout(CALL_TIMEOUT, future.instrument(span.clone())).await;
        let outcome = match &result {
            Ok(Ok(_)) => UpstreamOutcome::Success,
            Ok(Err(_)) => UpstreamOutcome::Error,
            Err(_) => UpstreamOutcome::Timeout,
        };
        span.record("outcome", outcome.as_str());
        self.metrics.record_upstream_request(outcome);
        match result {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(e)) => Err(UpstreamError::Other(e.to_string())),
            Err(_) => Err(UpstreamError::Timeout),
        }
    }

    fn sweep(&self) {
        self.cache.retain(|_, v| v.created_at.elapsed() < IDLE_TTL);
    }

    async fn connect(
        &self,
        server_url: &str,
        bearer_token: Option<String>,
    ) -> Result<UpstreamClient, UpstreamError> {
        // 1) Endpoint-level SSRF policy (scheme, port, IP-literal checks).
        let url = self.policy.validate_url(server_url)?;

        // 2) DNS-level check (loopback/private/link-local ranges when enforced).
        let resolver = PublicDnsResolver::new(self.policy);
        if let Some(host) = url.host_str() {
            resolver.resolve_checked(host).await?;
        }

        let permit = self
            .global_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| UpstreamError::Other(e.to_string()))?;
        let _held = permit; // held for the duration of initialize

        let mut transport_config = StreamableHttpClientTransportConfig::with_uri(url.to_string())
            .reinit_on_expired_session(true)
            .control_request_timeout(CONTROL_TIMEOUT)
            .max_sse_event_size(8 * 1024 * 1024);
        if let Some(token) = bearer_token {
            // The config expects the token WITHOUT the "Bearer " prefix.
            transport_config = transport_config.auth_header(token);
        }

        let transport = StreamableHttpClientTransport::from_config(transport_config);

        let connect_future = serve_client_with_lifecycle(
            (),
            transport,
            ClientLifecycleMode::Auto {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
                legacy_version: Some(ProtocolVersion::V_2025_11_25),
            },
        );

        let service = tokio::time::timeout(CONNECT_TIMEOUT, connect_future)
            .await
            .map_err(|_| UpstreamError::Other("upstream connection timed out".into()))?
            .map_err(|e| UpstreamError::Other(e.to_string()))?;

        Ok(service)
    }

    /// (server name, server version, protocol version) from a live session.
    pub fn server_info(service: &UpstreamClient) -> Option<(String, String, String)> {
        let info = service.peer_info()?;
        let server = info.server_info.as_ref()?;
        Some((
            server.name.to_string(),
            server.version.to_string(),
            info.protocol_version.to_string(),
        ))
    }
}
