//! Connections application service: CRUD, validation, testing, discovery,
//! credential management, and aggregated tools.
//!
//! Every operation is owner-scoped (ADR-0004). Credentials are encrypted at
//! rest; they are decrypted only in-memory to hand to the upstream client.

use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use uuid::Uuid;

use super::domain::{
    Connection, ConnectionError, ConnectionInput, TestResult, gateway_tool_name, sanitize_tool_part,
};
use super::infrastructure as repo;
use super::infrastructure::mcp_client::{UpstreamError, UpstreamManager};
use crate::modules::credentials::CredentialEncryption;

type UpstreamService = Arc<rmcp::service::RunningService<rmcp::service::RoleClient, ()>>;

pub struct ConnectionsService {
    pool: sqlx::PgPool,
    upstream: Arc<UpstreamManager>,
    policy: crate::platform::ssrf::SsrfPolicy,
    encryption: Arc<CredentialEncryption>,
}

impl ConnectionsService {
    /// Manager access for the gateway runtime (/mcp upstream routing).
    pub fn upstream(&self) -> &UpstreamManager {
        &self.upstream
    }

    pub fn new(
        pool: sqlx::PgPool,
        upstream: Arc<UpstreamManager>,
        policy: crate::platform::ssrf::SsrfPolicy,
        encryption: Arc<CredentialEncryption>,
    ) -> Self {
        Self {
            pool,
            upstream,
            policy,
            encryption,
        }
    }

    // -----------------------------------------------------------------------
    // CRUD
    // -----------------------------------------------------------------------

    pub async fn create(
        &self,
        owner_user_id: Uuid,
        input: ConnectionInput,
    ) -> Result<Value, ConnectionError> {
        let (display_name, description, url, auth_type, secret) =
            validate_input(&self.policy, &input)?;

        // Slug generation is rename-stable: derived once from the display name;
        // on slug collision (per owner) a short random suffix is appended.
        let base_slug = super::domain::slug_from_display_name(&display_name);
        let slug = match repo::find_slug_conflict(&self.pool, owner_user_id, &base_slug).await? {
            Some(_) => format!("{base_slug}-{}", random_suffix()),
            None => base_slug,
        };

        let connection = repo::insert(
            &self.pool,
            owner_user_id,
            &slug,
            &display_name,
            description.as_deref(),
            url.as_str(),
            auth_type,
        )
        .await
        .map_err(|e| match &e {
            // duplicate display name within this owner -> contract 409
            sqlx::Error::Database(db) if db.is_unique_violation() => ConnectionError::Duplicate,
            _ => ConnectionError::Database(e),
        })?;

        if let Some(secret) = secret {
            self.store_credential(&connection, &secret).await?;
        }

        crate::modules::audit::record(
            &self.pool,
            Some(owner_user_id),
            "connection.created",
            Some("connection"),
            Some(connection.id),
            serde_json::json!({ "name": display_name, "slug": slug }),
        )
        .await;

        self.decorate(&connection).await
    }

    pub async fn list(&self, owner_user_id: Uuid) -> Result<Vec<Value>, ConnectionError> {
        let rows = repo::list_for_owner(&self.pool, owner_user_id).await?;
        let mut out = Vec::with_capacity(rows.len());
        for connection in &rows {
            out.push(self.decorate(connection).await?);
        }
        Ok(out)
    }

    pub async fn get(&self, owner_user_id: Uuid, id: Uuid) -> Result<Value, ConnectionError> {
        let connection = repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .ok_or(ConnectionError::NotFound)?;
        self.decorate(&connection).await
    }

    pub async fn update(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
        input: ConnectionInput,
    ) -> Result<Value, ConnectionError> {
        let (display_name, description, url, auth_type, secret) =
            validate_input(&self.policy, &input)?;

        let existing = repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .ok_or(ConnectionError::NotFound)?;

        let updated = repo::update(
            &self.pool,
            owner_user_id,
            id,
            repo::UpdateSet {
                display_name: &display_name,
                description: description.as_deref(),
                server_url: url.as_str(),
                auth_type,
            },
        )
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(db) if db.is_unique_violation() => ConnectionError::Duplicate,
            _ => ConnectionError::Database(e),
        })?
        .ok_or(ConnectionError::NotFound)?;

        // Credential semantics across update:
        // - bearer + new secret  -> replace
        // - bearer, no secret    -> keep existing
        // - none                 -> remove stored credential
        match (auth_type, secret) {
            ("bearer", Some(secret)) => self.store_credential(&updated, &secret).await?,
            ("none", _) => repo::delete_credential(&self.pool, id).await?,
            _ => {
                // bearer without a new secret keeps the existing one; ensure it exists
                if existing.auth_type != "bearer" {
                    return Err(ConnectionError::Validation(
                        "auth_type bearer requires a credential".into(),
                    ));
                }
            }
        }

        // Upstream sessions may hold changed URLs/auth: invalidate the cache.
        self.upstream.invalidate(id);

        crate::modules::audit::record(
            &self.pool,
            Some(owner_user_id),
            "connection.updated",
            Some("connection"),
            Some(id),
            serde_json::json!({ "name": display_name }),
        )
        .await;

        self.decorate(&updated).await
    }

    pub async fn delete(&self, owner_user_id: Uuid, id: Uuid) -> Result<bool, ConnectionError> {
        let deleted = repo::delete(&self.pool, owner_user_id, id).await?;
        if deleted {
            self.upstream.invalidate(id);
            crate::modules::audit::record(
                &self.pool,
                Some(owner_user_id),
                "connection.deleted",
                Some("connection"),
                Some(id),
                serde_json::json!({}),
            )
            .await;
        }
        Ok(deleted)
    }

    pub async fn set_enabled(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
        enabled: bool,
    ) -> Result<Option<Value>, ConnectionError> {
        self.upstream.invalidate(id);
        let row = repo::set_enabled(&self.pool, owner_user_id, id, enabled).await?;
        let action = if enabled {
            "connection.enabled"
        } else {
            "connection.disabled"
        };
        crate::modules::audit::record(
            &self.pool,
            Some(owner_user_id),
            action,
            Some("connection"),
            Some(id),
            serde_json::json!({}),
        )
        .await;
        match row {
            Some(connection) => Ok(Some(self.decorate(&connection).await?)),
            None => Ok(None),
        }
    }

    // -----------------------------------------------------------------------
    // Testing, discovery & aggregation
    // -----------------------------------------------------------------------

    /// Validates an unsaved connection (wizard step); never persists.
    pub async fn validate_connection(
        &self,
        input: ConnectionInput,
    ) -> Result<TestResult, ConnectionError> {
        let (_, _, url, auth_type, secret) = validate_input(&self.policy, &input)?;
        let bearer = secret.filter(|_| auth_type == "bearer");
        self.probe_upstream(url.as_str(), bearer).await
    }

    /// Tests a saved connection and records the result + audit trail.
    pub async fn test(&self, owner_user_id: Uuid, id: Uuid) -> Result<TestResult, ConnectionError> {
        let connection = repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .ok_or(ConnectionError::NotFound)?;

        let bearer = self.load_bearer(&connection).await?;
        let result = self.probe_upstream(&connection.server_url, bearer).await?;

        repo::record_test_result(
            &self.pool,
            owner_user_id,
            id,
            result.ok,
            result.server_info.is_some(),
        )
        .await?;

        crate::modules::audit::record(
            &self.pool,
            Some(owner_user_id),
            "connection.tested",
            Some("connection"),
            Some(id),
            serde_json::json!({ "ok": result.ok }),
        )
        .await;

        Ok(result)
    }

    /// Re-runs capability discovery and stores a fresh snapshot; returns it.
    pub async fn refresh(&self, owner_user_id: Uuid, id: Uuid) -> Result<Value, ConnectionError> {
        let connection = repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .ok_or(ConnectionError::NotFound)?;

        let bearer = self.load_bearer(&connection).await?;
        // A fresh session captures current server metadata.
        self.upstream.invalidate(id);
        let service = self
            .connect_timed(&connection.server_url, bearer.clone())
            .await?;

        let peer = service.peer();
        let tools = tokio::time::timeout(std::time::Duration::from_secs(30), peer.list_all_tools())
            .await
            .map_err(|_| ConnectionError::Upstream("discovery timed out".into()))?
            .map_err(|e| ConnectionError::Upstream(format!("list tools failed: {e}")))?;

        let tools_json: Vec<Value> = tools
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ConnectionError::Upstream(format!("tool serialization failed: {e}")))?;

        let (server_name, server_version, protocol_version) =
            UpstreamManager::server_info(service.as_ref())
                .unwrap_or_else(|| ("unknown".into(), "unknown".into(), "unknown".into()));

        let _captured_at = crate::modules::catalog::store_snapshot(
            &self.pool,
            id,
            Some(server_name.as_str()),
            Some(server_version.as_str()),
            Some(protocol_version.as_str()),
            Value::Array(tools_json),
        )
        .await?;

        repo::record_test_result(&self.pool, owner_user_id, id, true, true).await?;

        crate::modules::audit::record(
            &self.pool,
            Some(owner_user_id),
            "connection.refreshed",
            Some("connection"),
            Some(id),
            serde_json::json!({ "tools": tools.len() }),
        )
        .await;

        self.capabilities(owner_user_id, id).await
    }

    /// Latest capability snapshot for an owned connection (never 404s empty).
    pub async fn capabilities(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
    ) -> Result<Value, ConnectionError> {
        // Ownership check happens inside the catalog query join; still return
        // 404 for unknown ids to keep contract behavior uniform.
        let exists = repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .is_some();
        if !exists {
            return Err(ConnectionError::NotFound);
        }

        let row = crate::modules::catalog::latest_for_owner(&self.pool, owner_user_id, id).await?;
        Ok(match row {
            Some(row) => serde_json::json!({
                "connection_id": row.connection_id,
                "server_info": match (&row.server_name, &row.server_version, &row.protocol_version) {
                    (Some(n), Some(v), Some(p)) => serde_json::json!({
                        "name": n, "version": v, "protocol_version": p
                    }),
                    _ => Value::Null,
                },
                "tools": row.tools,
                "captured_at": rfc3339(row.captured_at),
            }),
            None => serde_json::json!({
                "connection_id": id,
                "server_info": Value::Null,
                "tools": [],
                "captured_at": None::<String>,
            }),
        })
    }

    /// All tools across the user's enabled connections (for /explorer + gateway).
    pub async fn aggregated_tools(
        &self,
        owner_user_id: Uuid,
    ) -> Result<Vec<crate::modules::catalog::AggregatedTool>, ConnectionError> {
        crate::modules::catalog::aggregated_tools_for_owner(&self.pool, owner_user_id)
            .await
            .map_err(ConnectionError::from)
    }

    /// Gateway-facing: resolve a namespaced tool name to
    /// (connection, upstream tool name) — only for the caller's own connections.
    pub async fn resolve_gateway_tool(
        &self,
        owner_user_id: Uuid,
        gateway_tool: &str,
    ) -> Result<Option<(Connection, String)>, ConnectionError> {
        let (prefix, tool_name) = match gateway_tool.split_once("__") {
            Some(pair) => pair,
            None => return Ok(None),
        };
        let rows = repo::list_for_owner(&self.pool, owner_user_id).await?;
        for connection in rows {
            if !connection.enabled {
                continue;
            }
            if sanitize_tool_part(&connection.slug) == prefix {
                return Ok(Some((connection, tool_name.to_string())));
            }
        }
        Ok(None)
    }

    /// Live-first tool aggregation for the gateway's tools/list: per enabled
    /// connection, use the live upstream tool list when reachable; otherwise
    /// fall back to that connection's latest capability snapshot.
    pub async fn gateway_visible_tools(
        &self,
        owner_user_id: Uuid,
    ) -> Result<Vec<crate::modules::catalog::AggregatedTool>, ConnectionError> {
        let connections = repo::list_for_owner(&self.pool, owner_user_id).await?;
        let mut out = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

        for connection in connections.iter().filter(|c| c.enabled) {
            let tools = match self.try_live_tools(connection).await {
                Ok(tools) => tools,
                Err(_) => self.snapshot_entries(owner_user_id, connection.id).await?,
            };

            for (tool_name, title, description, input_schema) in tools {
                let gateway_name = gateway_tool_name(&connection.slug, &tool_name);
                if !seen.insert(gateway_name.clone()) {
                    continue;
                }
                out.push(crate::modules::catalog::AggregatedTool {
                    connection_id: connection.id,
                    connection_slug: connection.slug.clone(),
                    connection_name: connection.display_name.clone(),
                    gateway_tool_name: gateway_name,
                    tool_name,
                    title,
                    description,
                    input_schema,
                });
            }
        }
        Ok(out)
    }

    /// Best-effort live tool enumeration (bounded per-connection attempt).
    async fn try_live_tools(
        &self,
        connection: &Connection,
    ) -> Result<Vec<(String, Option<String>, String, Value)>, ConnectionError> {
        let bearer = self.load_bearer(connection).await?;
        let service = self.connect_timed(&connection.server_url, bearer).await?;
        let peer = service.peer();
        let tools = tokio::time::timeout(std::time::Duration::from_secs(5), peer.list_all_tools())
            .await
            .map_err(|_| ConnectionError::Upstream("discovery timed out".into()))?
            .map_err(|e| ConnectionError::Upstream(format!("list tools failed: {e}")))?;
        Ok(tools
            .iter()
            .flat_map(|tool| {
                serde_json::to_value(tool).ok().map(|t| {
                    let name = t
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let title = t
                        .get("title")
                        .and_then(Value::as_str)
                        .map(ToString::to_string);
                    let description = t
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let schema = t
                        .get("inputSchema")
                        .cloned()
                        .or_else(|| t.get("input_schema").cloned())
                        .unwrap_or(serde_json::json!({ "type": "object" }));
                    (name, title, description, schema)
                })
            })
            .collect())
    }

    /// Snapshot-based tool entries for one owned connection (empty when none).
    async fn snapshot_entries(
        &self,
        owner_user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<Vec<(String, Option<String>, String, Value)>, ConnectionError> {
        let row =
            crate::modules::catalog::latest_for_owner(&self.pool, owner_user_id, connection_id)
                .await
                .map_err(ConnectionError::from)?;
        Ok(row
            .map(|row| row.tools.as_array().cloned().unwrap_or_default())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|t| {
                let name = t.get("name")?.as_str()?.to_string();
                let title = t
                    .get("title")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                let description = t
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let schema = t
                    .get("inputSchema")
                    .cloned()
                    .or_else(|| t.get("input_schema").cloned())
                    .unwrap_or(serde_json::json!({ "type": "object" }));
                Some((name, title, description, schema))
            })
            .collect())
    }

    /// Decrypted bearer token for a live connection (in-memory only).
    pub async fn load_bearer(
        &self,
        connection: &Connection,
    ) -> Result<Option<String>, ConnectionError> {
        if connection.auth_type != "bearer" {
            return Ok(None);
        }
        let (ciphertext, _) =
            repo::credential_for_owner(&self.pool, connection.owner_user_id, connection.id)
                .await?
                .ok_or_else(|| {
                    ConnectionError::Upstream(
                        "connection requires a credential that is not stored".into(),
                    )
                })?;
        let secret = self.encryption.decrypt_secret(&ciphertext).map_err(|_| {
            ConnectionError::Upstream("stored credential could not be decrypted".into())
        })?;
        Ok(Some(secret))
    }

    // -----------------------------------------------------------------------
    // Internals
    // -----------------------------------------------------------------------

    async fn store_credential(
        &self,
        connection: &Connection,
        secret: &str,
    ) -> Result<(), ConnectionError> {
        let envelope = self
            .encryption
            .encrypt_secret(secret)
            .map_err(|e| ConnectionError::Upstream(format!("encryption failure: {e}")))?;
        let key_id = self.encryption.active_key_id().to_string();
        repo::upsert_credential(&self.pool, connection.id, &envelope, &key_id).await?;
        Ok(())
    }

    async fn decorate(&self, c: &Connection) -> Result<Value, ConnectionError> {
        let has_credential = if c.auth_type == "bearer" {
            repo::credential_for_owner(&self.pool, c.owner_user_id, c.id)
                .await?
                .is_some()
        } else {
            false
        };
        ConnectionView::from_connection(c, has_credential)
            .to_json()
            .map_err(|e| ConnectionError::Upstream(e.to_string()))
    }

    /// One-shot probe (connect, gather server info, disconnect); never cached.
    async fn probe_upstream(
        &self,
        url: &str,
        bearer: Option<String>,
    ) -> Result<TestResult, ConnectionError> {
        let started = Instant::now();

        let outcome = self.connect_timed(url, bearer.clone()).await;

        match outcome {
            Ok(service) => {
                let latency_ms = started.elapsed().as_millis() as i64;
                let (server_name, server_version, protocol) =
                    UpstreamManager::server_info(&service)
                        .unwrap_or_else(|| ("unknown".into(), "unknown".into(), "unknown".into()));
                service.cancellation_token().cancel();
                Ok(TestResult {
                    ok: true,
                    latency_ms: Some(latency_ms),
                    server_info: Some(super::domain::ServerInfo {
                        name: server_name,
                        version: server_version,
                        protocol_version: protocol,
                    }),
                    error: None,
                    checked_at: rfc3339_now(),
                })
            }
            Err(err) => {
                let latency_ms = started.elapsed().as_millis() as i64;
                Ok(TestResult {
                    ok: false,
                    latency_ms: Some(latency_ms),
                    server_info: None,
                    error: Some(map_probe_error(err)),
                    checked_at: rfc3339_now(),
                })
            }
        }
    }

    async fn connect_timed(
        &self,
        url: &str,
        bearer: Option<String>,
    ) -> Result<UpstreamService, ConnectionError> {
        let future = self.upstream.probe(url, bearer);
        match tokio::time::timeout(std::time::Duration::from_secs(20), future).await {
            Ok(result) => result.map_err(UpstreamError::into_connection_error),
            Err(_) => Err(ConnectionError::Upstream("connection timed out".into())),
        }
    }
}

/// API view mirroring the contract's `Connection` schema.
#[derive(serde::Serialize)]
pub struct ConnectionView {
    pub id: Uuid,
    pub display_name: String,
    pub description: Option<String>,
    pub server_url: String,
    pub transport_type: String,
    pub auth_type: String,
    pub status: String,
    pub enabled: bool,
    pub slug: String,
    pub has_credential: bool,
    pub last_connected_at: Option<time::OffsetDateTime>,
    pub last_test_at: Option<time::OffsetDateTime>,
    pub last_test_ok: Option<bool>,
    pub created_at: time::OffsetDateTime,
    pub updated_at: time::OffsetDateTime,
}

impl ConnectionView {
    fn from_connection(c: &Connection, has_credential: bool) -> Self {
        Self {
            id: c.id,
            display_name: c.display_name.clone(),
            description: c.description.clone(),
            server_url: c.server_url.clone(),
            transport_type: c.transport_type.clone(),
            auth_type: c.auth_type.clone(),
            status: c.status.clone(),
            enabled: c.enabled,
            slug: c.slug.clone(),
            has_credential,
            last_connected_at: c.last_connected_at,
            last_test_at: c.last_test_at,
            last_test_ok: c.last_test_ok,
            created_at: c.created_at,
            updated_at: c.updated_at,
        }
    }

    fn to_json(&self) -> Result<Value, serde_json::Error> {
        serde_json::to_value(self)
    }
}

fn random_suffix() -> String {
    use rand::TryRngCore;
    let mut bytes = [0u8; 3];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .expect("OS CSPRNG unavailable");
    hex::encode(bytes)
}

fn rfc3339(t: time::OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn rfc3339_now() -> String {
    rfc3339(time::OffsetDateTime::now_utc())
}

fn map_probe_error(err: ConnectionError) -> super::domain::TestError {
    let (code, message) = match &err {
        ConnectionError::Ssrf(e) => ("ssrf_blocked", format!("target blocked by policy: {e}")),
        ConnectionError::Upstream(msg) => {
            let text = msg.to_lowercase();
            if text.contains("unauthorized") || text.contains("401") || text.contains("forbidden") {
                (
                    "auth_failed",
                    "authentication failed at the upstream server".into(),
                )
            } else if text.contains("timed out") || text.contains("timeout") {
                ("timeout", "upstream did not respond in time".into())
            } else if text.contains("protocol") || text.contains("mcp") {
                ("protocol_error", msg.clone())
            } else {
                ("network_error", msg.clone())
            }
        }
        other => ("protocol_error", format!("connection failed: {other}")),
    };
    super::domain::TestError {
        code: code.into(),
        message,
    }
}

type ValidatedConnectionInput = (
    String,
    Option<String>,
    url::Url,
    &'static str,
    Option<String>,
);

fn validate_input(
    policy: &crate::platform::ssrf::SsrfPolicy,
    input: &ConnectionInput,
) -> Result<ValidatedConnectionInput, ConnectionError> {
    let display_name = input.display_name.trim();
    if display_name.is_empty() || display_name.len() > 100 {
        return Err(ConnectionError::Validation(
            "display_name must be 1-100 characters".into(),
        ));
    }
    if let Some(d) = &input.description
        && d.len() > 500
    {
        return Err(ConnectionError::Validation(
            "description must be at most 500 characters".into(),
        ));
    }
    let url = policy
        .validate_url(input.server_url.trim())
        .map_err(ConnectionError::Ssrf)?;

    let auth_type =
        super::domain::AuthType::parse(&input.auth_type).map_err(ConnectionError::Validation)?;
    let secret = match auth_type {
        super::domain::AuthType::Bearer => {
            let s = input
                .credential
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if s.is_none() {
                return Err(ConnectionError::Validation(
                    "auth_type bearer requires a credential".into(),
                ));
            }
            s.map(ToString::to_string)
        }
        super::domain::AuthType::None => {
            if input.credential.as_deref().map(str::trim).is_some() {
                return Err(ConnectionError::Validation(
                    "credential is only valid when auth_type is bearer".into(),
                ));
            }
            None
        }
    };

    Ok((
        display_name.to_string(),
        input.description.clone(),
        url,
        auth_type.as_str(),
        secret,
    ))
}

impl UpstreamError {
    pub fn into_connection_error(self) -> ConnectionError {
        match self {
            UpstreamError::Ssrf(e) => ConnectionError::Ssrf(e),
            UpstreamError::Other(e) => ConnectionError::Upstream(e),
            UpstreamError::Timeout => ConnectionError::Upstream("upstream timed out".into()),
        }
    }
}
