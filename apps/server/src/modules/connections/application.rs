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
use crate::modules::jev::{self, JevProvider, TRANSPORT_BUILTIN};

type UpstreamService = Arc<rmcp::service::RunningService<rmcp::service::RoleClient, ()>>;

pub struct ConnectionsService {
    pool: sqlx::PgPool,
    upstream: Arc<UpstreamManager>,
    policy: crate::platform::ssrf::SsrfPolicy,
    encryption: Arc<CredentialEncryption>,
    browser_base_url: url::Url,
    /// Builtin tool provider (builtin://jev connections execute here, not
    /// against an upstream MCP session).
    builtin: Arc<JevProvider>,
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
        browser_base_url: url::Url,
        builtin: Arc<JevProvider>,
    ) -> Self {
        Self {
            pool,
            upstream,
            policy,
            encryption,
            browser_base_url,
            builtin,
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
        // The gateway's own namespace is reserved (ADR-0009 meta tools).
        let base_slug = super::domain::slug_from_display_name(&display_name);
        let reserved = base_slug == crate::modules::gateway::toolsearch::RESERVED_SLUG;
        let slug = match reserved
            || repo::find_slug_conflict(&self.pool, owner_user_id, &base_slug)
                .await?
                .is_some()
        {
            true => format!("{base_slug}-{}", random_suffix()),
            false => base_slug,
        };

        let connection = repo::insert(
            &self.pool,
            owner_user_id,
            &slug,
            &display_name,
            description.as_deref(),
            url.as_str(),
            auth_type,
            jev::transport_type_for(url.as_str()),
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
        let existing = repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .ok_or(ConnectionError::NotFound)?;
        let has_token = existing.auth_type == "bearer"
            && repo::credential_for_owner(&self.pool, owner_user_id, id)
                .await?
                .is_some();
        let (display_name, description, url, auth_type, secret) =
            validate_edit(&self.policy, &input, has_token)?;

        let updated = repo::update(
            &self.pool,
            owner_user_id,
            id,
            repo::UpdateSet {
                display_name: &display_name,
                description: description.as_deref(),
                server_url: url.as_str(),
                auth_type,
                transport_type: jev::transport_type_for(url.as_str()),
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
        // - bearer, no secret    -> keep existing (validate_edit checked that there is one)
        // - oauth, same server   -> keep the provider tokens
        // - anything else        -> remove stored credential
        let same_sign_in = existing.auth_type == "oauth" && existing.server_url == url.as_str();
        match (auth_type, secret) {
            ("bearer", Some(secret)) => self.store_credential(&updated, &secret).await?,
            ("bearer", None) => {}
            ("oauth", _) if same_sign_in => {}
            _ => repo::delete_credential(&self.pool, id).await?,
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
        if url.scheme() == BUILTIN_SCHEME {
            return Ok(self.probe_builtin(secret).await);
        }
        let bearer = secret.filter(|_| auth_type == "bearer");
        self.probe_upstream(url.as_str(), bearer).await
    }

    /// Tests a saved connection and records the result + audit trail.
    pub async fn test(&self, owner_user_id: Uuid, id: Uuid) -> Result<TestResult, ConnectionError> {
        let connection = repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .ok_or(ConnectionError::NotFound)?;

        // Credential loading (bearer secret / oauth refresh) is part of the
        // test: failures surface as a graceful auth_failed TestResult, not a
        // transport error, so the UI can render actionable guidance.
        let result = if is_builtin(&connection) {
            match self.upstream_bearer(&connection).await {
                Ok(bearer) => self.probe_builtin(bearer).await,
                Err(e) => crate_test_failure(e),
            }
        } else {
            match self.upstream_bearer(&connection).await {
                Ok(bearer) => self.probe_upstream(&connection.server_url, bearer).await?,
                Err(e) => crate_test_failure(e),
            }
        };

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

        if is_builtin(&connection) {
            return self.refresh_builtin(owner_user_id, &connection).await;
        }

        let bearer = self.upstream_bearer(&connection).await?;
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

    /// Builtin connections need no discovery round-trip: the catalog and the
    /// snapshot both come from this build, so Refresh only persists them.
    async fn refresh_builtin(
        &self,
        owner_user_id: Uuid,
        connection: &Connection,
    ) -> Result<Value, ConnectionError> {
        let entries = builtin_tool_entries();
        let tools_json: Vec<Value> = entries
            .iter()
            .map(|(name, title, description, schema)| {
                serde_json::json!({
                    "name": name, "title": title,
                    "description": description, "inputSchema": schema,
                })
            })
            .collect();

        crate::modules::catalog::store_snapshot(
            &self.pool,
            connection.id,
            Some(jev::BUILTIN_SERVER_NAME),
            Some(self.builtin.model()),
            Some(jev::TRANSPORT_BUILTIN),
            Value::Array(tools_json),
        )
        .await?;

        repo::record_test_result(&self.pool, owner_user_id, connection.id, true, true).await?;

        crate::modules::audit::record(
            &self.pool,
            Some(owner_user_id),
            "connection.refreshed",
            Some("connection"),
            Some(connection.id),
            serde_json::json!({ "tools": entries.len() }),
        )
        .await;

        self.capabilities(owner_user_id, connection.id).await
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

    /// Sets up an OAuth authorization-code flow for an owner-owned connection:
    /// discovers the provider's metadata, dynamically registers, persists the
    /// single-use flow, returns the browser-facing authorization URL.
    pub async fn start_authorization(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
    ) -> Result<Value, ConnectionError> {
        let connection = repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .ok_or(ConnectionError::NotFound)?;
        if connection.auth_type != "oauth" {
            return Err(ConnectionError::Validation(
                "authorization flow applies only to auth_type=oauth connections".into(),
            ));
        }

        let discovered = super::infrastructure::oauth::discover_protected_resource(
            &self.policy,
            &connection.server_url,
        )
        .await
        .map_err(|e| match e {
            super::infrastructure::oauth::OAuthProviderError::Ssrf(e) => ConnectionError::Ssrf(e),
            other => ConnectionError::Upstream(format!("provider discovery failed: {other}")),
        })?;

        let redirect_uri = self.browser_redirect_uri()?;

        let server = &discovered.server;
        let registration_endpoint = server.registration_endpoint.as_deref().ok_or_else(|| {
            ConnectionError::Validation(
                "the provider does not support dynamic client registration; ask an administrator \
                 to register GateOS manually (not supported in this build)"
                    .into(),
            )
        })?;

        let scope = if discovered.scopes.is_empty() {
            server
                .scopes_supported
                .first()
                .cloned()
                .unwrap_or_else(|| "mcp".into())
        } else {
            discovered.scopes.join(" ")
        };

        let registration = super::infrastructure::oauth::register_client(
            &self.policy,
            registration_endpoint,
            redirect_uri.as_str(),
            "GateOS",
            Some(&scope),
        )
        .await
        .map_err(|e| match e {
            super::infrastructure::oauth::OAuthProviderError::Ssrf(e) => ConnectionError::Ssrf(e),
            other => ConnectionError::Upstream(format!("{other}")),
        })?;

        let client_secret_envelope = match &registration.client_secret {
            Some(secret) => Some(
                self.encryption
                    .encrypt_secret(secret)
                    .map_err(|e| ConnectionError::Upstream(format!("encryption failure: {e}")))?,
            ),
            None => None,
        };

        let state = crate::platform::crypto::generate_token("");
        let (verifier, challenge) = super::domain::generate_pkce();
        let authorization_url = super::infrastructure::oauth::authorization_url(
            server,
            &registration.client_id,
            redirect_uri.as_str(),
            &scope,
            &challenge,
            &state,
        )
        .map_err(|e| ConnectionError::Upstream(e.to_string()))?;

        repo::save_provider_flow(
            &self.pool,
            owner_user_id,
            id,
            &super::domain::hash_flow_state(&state),
            &verifier,
            &registration.client_id,
            client_secret_envelope.as_deref(),
            redirect_uri.as_str(),
            &server.authorization_endpoint,
            &server.token_endpoint,
            Some(&scope),
            std::time::Duration::from_secs(600),
        )
        .await?;

        Ok(serde_json::json!({
            "authorization_url": authorization_url.to_string(),
            "provider": server.issuer,
            "scope": scope,
        }))
    }

    /// Consumes a provider OAuth callback (code+state): exchanges the code,
    /// stores the tokens in the encrypted vault, audits the result. Returns
    /// the connection id for the post-callback redirect.
    pub async fn complete_provider_flow(
        &self,
        code: Option<&str>,
        state: Option<&str>,
    ) -> Result<Uuid, ConnectionError> {
        let flow = match state.map(super::domain::hash_flow_state) {
            Some(state_hash) => repo::take_provider_flow(&self.pool, &state_hash)
                .await?
                .ok_or(ConnectionError::Validation(
                    "unknown, expired, or reused authorization flow".into(),
                ))?,
            None => {
                return Err(ConnectionError::Validation(
                    "missing state parameter".into(),
                ));
            }
        };

        let code = code.ok_or(ConnectionError::Validation("missing code parameter".into()))?;
        let client_secret = match &flow.client_secret_envelope {
            Some(envelope) => Some(self.encryption.decrypt_secret(envelope).map_err(|_| {
                ConnectionError::Upstream("stored client secret could not be decrypted".into())
            })?),
            None => None,
        };

        let credentials = super::infrastructure::oauth::exchange_code_at(
            &self.policy,
            &flow.token_endpoint,
            &flow.client_id,
            client_secret.as_deref(),
            &flow.redirect_uri,
            code,
            &flow.code_verifier,
        )
        .await
        .map_err(|e| ConnectionError::Upstream(format!("token exchange failed: {e}")))?;

        let document = super::domain::OAuthTokenDocument {
            access_token: credentials.access_token,
            refresh_token: credentials.refresh_token,
            expires_at: credentials.expires_at.map(rfc3339_at),
            client_id: credentials.client_id,
            client_secret: credentials.client_secret,
            scope: credentials.scope,
            token_endpoint: Some(flow.token_endpoint.clone()),
        };
        self.store_oauth_document(flow.connection_id, &document)
            .await?;

        crate::modules::audit::record(
            &self.pool,
            Some(flow.user_id),
            "connection.authorized",
            Some("connection"),
            Some(flow.connection_id),
            serde_json::json!({}),
        )
        .await;

        // Auto-import capabilities right after authorization: a provider
        // connection should show its tools the moment consent finishes, not
        // require a manual "Refresh capabilities". Best-effort — authorization
        // already succeeded, discovery failure must not fail the callback.
        if let Err(e) = self.refresh(flow.user_id, flow.connection_id).await {
            tracing::warn!(
                connection_id = %flow.connection_id,
                error = %e,
                "post-authorization capability discovery failed; user can retry from the connection page"
            );
        }

        Ok(flow.connection_id)
    }

    /// Reads the encrypted vault document for a connection (Oauth vault entry).
    async fn load_oauth_document(
        &self,
        connection: &Connection,
    ) -> Result<super::domain::OAuthTokenDocument, ConnectionError> {
        let (ciphertext, _) =
            repo::credential_for_owner(&self.pool, connection.owner_user_id, connection.id)
                .await?
                .ok_or_else(|| {
                    ConnectionError::Upstream(
                        "connection requires provider authorization — authorize it first".into(),
                    )
                })?;
        let plaintext = self.encryption.decrypt_secret(&ciphertext).map_err(|_| {
            ConnectionError::Upstream("stored provider tokens could not be decrypted".into())
        })?;
        serde_json::from_str(&plaintext).map_err(|_| {
            ConnectionError::Upstream("stored provider token document is malformed".into())
        })
    }

    async fn store_oauth_document(
        &self,
        connection_id: Uuid,
        document: &super::domain::OAuthTokenDocument,
    ) -> Result<(), ConnectionError> {
        let plaintext = serde_json::to_string(document)
            .map_err(|e| ConnectionError::Upstream(format!("token serialization failed: {e}")))?;
        let envelope = self
            .encryption
            .encrypt_secret(&plaintext)
            .map_err(|e| ConnectionError::Upstream(format!("encryption failure: {e}")))?;
        let key_id = self.encryption.active_key_id().to_string();
        repo::upsert_credential(&self.pool, connection_id, &envelope, &key_id).await?;
        Ok(())
    }

    /// Authorization bearer for an upstream call by auth type:
    /// none → absent, bearer → static secret, oauth → access token with
    /// automatic refresh rotation (≥120s safety margin).
    pub async fn upstream_bearer(
        &self,
        connection: &Connection,
    ) -> Result<Option<String>, ConnectionError> {
        match connection.auth_type.as_str() {
            "none" => Ok(None),
            "bearer" => self.load_bearer(connection).await,
            "oauth" => {
                let document = self.load_oauth_document(connection).await?;

                let expired_or_near = document
                    .expires_at
                    .as_deref()
                    .and_then(|raw| {
                        time::OffsetDateTime::parse(
                            raw,
                            &time::format_description::well_known::Rfc3339,
                        )
                        .ok()
                    })
                    .map(|expires| {
                        let now = time::OffsetDateTime::now_utc();
                        expires - now < time::Duration::seconds(120)
                    })
                    .unwrap_or(false);

                let refresh_token = match &document.refresh_token {
                    Some(token) => token.clone(),
                    None if !expired_or_near => return Ok(Some(document.access_token)),
                    None => {
                        return Err(ConnectionError::Upstream(
                            "provider token expired and no refresh token is stored — re-authorize the connection"
                                .into(),
                        ))
                    }
                };

                if !expired_or_near {
                    return Ok(Some(document.access_token));
                }

                let endpoint = document.token_endpoint.clone().ok_or_else(|| {
                    ConnectionError::Upstream(
                        "token endpoint unknown — re-authorize the connection".into(),
                    )
                })?;
                let refreshed = super::infrastructure::oauth::refresh_tokens(
                    &self.policy,
                    &endpoint,
                    &document.client_id,
                    document.client_secret.as_deref(),
                    &refresh_token,
                )
                .await;

                match refreshed {
                    Ok(creds) => {
                        let refreshed_document = super::domain::OAuthTokenDocument {
                            access_token: creds.access_token,
                            refresh_token: creds.refresh_token.or(document.refresh_token.clone()),
                            expires_at: creds.expires_at.map(rfc3339_at),
                            client_id: creds.client_id,
                            client_secret: creds.client_secret.or(document.client_secret.clone()),
                            scope: creds.scope.or(document.scope.clone()),
                            token_endpoint: document.token_endpoint.clone(),
                        };
                        self.store_oauth_document(connection.id, &refreshed_document)
                            .await?;
                        crate::modules::audit::record(
                            &self.pool,
                            Some(connection.owner_user_id),
                            "connection.oauth_refreshed",
                            Some("connection"),
                            Some(connection.id),
                            serde_json::json!({}),
                        )
                        .await;
                        Ok(Some(refreshed_document.access_token))
                    }
                    // Refresh failure: keep the old tokens; ask for re-auth.
                    Err(e) => Err(ConnectionError::Upstream(format!(
                        "provider token refresh failed ({}): re-authorize the connection",
                        e
                    ))),
                }
            }
            other => Err(ConnectionError::Validation(format!(
                "unsupported connection auth type: {other}"
            ))),
        }
    }

    fn browser_redirect_uri(&self) -> Result<url::Url, ConnectionError> {
        self.browser_base_url
            .join("/auth/provider/callback")
            .map_err(|e| {
                ConnectionError::Validation(format!("browser base url misconfigured: {e}"))
            })
    }

    /// Live-first tool aggregation for the gateway's tools/list: per enabled
    /// connection, use the live upstream tool list when reachable; otherwise
    /// fall back to that connection's latest capability snapshot.
    /// Owned connection domain row (None when foreign id / not found).
    pub async fn get_domain(
        &self,
        pool: &sqlx::PgPool,
        owner_user_id: Uuid,
        id: Uuid,
    ) -> Result<Option<Connection>, ConnectionError> {
        repo::find_owned(pool, owner_user_id, id)
            .await
            .map_err(ConnectionError::from)
    }

    /// Live-first bounded tool enumeration for one owned connection with
    /// snapshot fallback.
    pub(crate) async fn catalog_entries(
        &self,
        owner_user_id: Uuid,
        connection: &Connection,
    ) -> Result<Vec<(String, Option<String>, String, Value)>, ConnectionError> {
        let tools = match self.try_live_tools(connection).await {
            Ok(tools) => tools,
            Err(_) => self.snapshot_entries(owner_user_id, connection.id).await?,
        };
        Ok(tools)
    }

    /// Display names of the owner's enabled connections (no upstream calls).
    pub async fn enabled_connection_names(
        &self,
        owner_user_id: Uuid,
    ) -> Result<Vec<String>, ConnectionError> {
        Ok(repo::list_for_owner(&self.pool, owner_user_id)
            .await?
            .into_iter()
            .filter(|c| c.enabled)
            .map(|c| c.display_name)
            .collect())
    }

    pub async fn gateway_visible_tools(
        &self,
        owner_user_id: Uuid,
    ) -> Result<Vec<crate::modules::catalog::AggregatedTool>, ConnectionError> {
        let connections = repo::list_for_owner(&self.pool, owner_user_id).await?;
        let mut out = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

        for connection in connections.iter().filter(|c| c.enabled) {
            // Same semantics as before this refactor: live failure falls back
            // to the snapshot path; a failing snapshot read fails the listing.
            let tools = self.catalog_entries(owner_user_id, connection).await?;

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
        // Builtin tools are defined by this build: no discovery, no network.
        if is_builtin(connection) {
            return Ok(builtin_tool_entries());
        }
        let bearer = self.upstream_bearer(connection).await?;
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
        // A stored credential covers bearer secrets and OAuth token documents.
        let has_credential = if c.auth_type == "bearer" || c.auth_type == "oauth" {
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

    /// Credential check for a builtin connection: an authenticated GET that
    /// verifies the TypeSafe key without spending answer tokens.
    async fn probe_builtin(&self, bearer: Option<String>) -> TestResult {
        let started = Instant::now();
        let api_key = match bearer {
            // Same message shape as a missing bearer credential on live
            // connections, so the UI renders one auth_failed guidance card.
            None => return crate_test_failure(missing_credential_error()),
            Some(key) => key,
        };
        match self.builtin.probe(&api_key).await {
            Ok(()) => TestResult {
                ok: true,
                latency_ms: Some(started.elapsed().as_millis() as i64),
                server_info: Some(super::domain::ServerInfo {
                    name: jev::BUILTIN_SERVER_NAME.to_owned(),
                    version: self.builtin.model().to_owned(),
                    protocol_version: TRANSPORT_BUILTIN.to_owned(),
                }),
                error: None,
                checked_at: rfc3339_now(),
            },
            Err(message) => {
                let code = if message.contains("rejected") {
                    "auth_failed"
                } else {
                    "network_error"
                };
                TestResult {
                    ok: false,
                    latency_ms: Some(started.elapsed().as_millis() as i64),
                    server_info: None,
                    error: Some(super::domain::TestError {
                        code: code.to_owned(),
                        message,
                    }),
                    checked_at: rfc3339_now(),
                }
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
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub last_connected_at: Option<time::OffsetDateTime>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub last_test_at: Option<time::OffsetDateTime>,
    pub last_test_ok: Option<bool>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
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

fn rfc3339_at(instant: std::time::Instant) -> String {
    let now = time::OffsetDateTime::now_utc();
    let secs = instant.duration_since(std::time::Instant::now()).as_secs() as i64;
    let expires = now + time::Duration::seconds(secs);
    rfc3339(expires)
}

fn rfc3339(t: time::OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn rfc3339_now() -> String {
    rfc3339(time::OffsetDateTime::now_utc())
}

/// Builds a failed TestResult from a pre-connect failure (auth/missing tokens).
fn crate_test_failure(err: ConnectionError) -> TestResult {
    TestResult {
        ok: false,
        latency_ms: None,
        server_info: None,
        error: Some(map_probe_error(err)),
        checked_at: rfc3339_now(),
    }
}

fn map_probe_error(err: ConnectionError) -> super::domain::TestError {
    let (code, message) = match &err {
        ConnectionError::Ssrf(e) => ("ssrf_blocked", format!("target blocked by policy: {e}")),
        ConnectionError::Upstream(msg) => {
            let text = msg.to_lowercase();
            // Auth-challenge signals come in many shapes (401/403 status codes,
            // rmcp's "Auth required" wording); classify before anything else.
            if text.contains("auth required")
                || text.contains("unauthorized")
                || text.contains("authentication")
                || text.contains("authorization")
                || text.contains("re-authorize")
                || text.contains("401")
                || text.contains("403")
                || text.contains("forbidden")
            {
                (
                    "auth_failed",
                    "the upstream server rejected the credential (401) — check the token, or switch to provider sign-in (OAuth) for MCP servers like Notion"
                        .into(),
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

const BUILTIN_SCHEME: &str = "builtin";

/// Builtin connections carry the transport in their persisted column: tools
/// live inside this build, so nothing ever dials connection.server_url.
fn is_builtin(connection: &Connection) -> bool {
    connection.transport_type == BUILTIN_SCHEME
}

fn missing_credential_error() -> ConnectionError {
    ConnectionError::Upstream("connection requires a credential that is not stored".into())
}

/// The builtin catalog, shaped for the gateway's tools/list flow.
fn builtin_tool_entries() -> Vec<(String, Option<String>, String, Value)> {
    jev::tools::tool_catalog()
        .into_iter()
        .map(|tool| {
            (
                tool.name.to_owned(),
                None,
                tool.description.to_owned(),
                tool.input_schema,
            )
        })
        .collect()
}

fn validate_input(
    policy: &crate::platform::ssrf::SsrfPolicy,
    input: &ConnectionInput,
) -> Result<ValidatedConnectionInput, ConnectionError> {
    validate_edit(policy, input, false)
}

/// `has_token`: a bearer token is stored already, so the input may leave it out.
fn validate_edit(
    policy: &crate::platform::ssrf::SsrfPolicy,
    input: &ConnectionInput,
    has_token: bool,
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
    let server_url = input.server_url.trim();
    let url = match server_url.strip_prefix("builtin://") {
        Some(_) => jev::validate_builtin_url(server_url).map_err(ConnectionError::Validation)?,
        None => policy
            .validate_url(server_url)
            .map_err(ConnectionError::Ssrf)?,
    };

    let auth_type =
        super::domain::AuthType::parse(&input.auth_type).map_err(ConnectionError::Validation)?;
    if url.scheme() == BUILTIN_SCHEME && auth_type != super::domain::AuthType::Bearer {
        return Err(ConnectionError::Validation(
            "builtin connections require auth_type bearer with the provider's API key \
             as the credential"
                .into(),
        ));
    }
    let secret = match auth_type {
        super::domain::AuthType::Bearer => {
            let s = input
                .credential
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if s.is_none() && !has_token {
                return Err(ConnectionError::Validation(
                    "auth_type bearer requires a credential".into(),
                ));
            }
            s.map(ToString::to_string)
        }
        super::domain::AuthType::Oauth => {
            if input.credential.as_deref().map(str::trim).is_some() {
                return Err(ConnectionError::Validation(
                    "credential is only valid when auth_type is bearer; OAuth connections are                      authorized through the provider flow"
                        .into(),
                ));
            }
            None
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

#[cfg(test)]
mod builtin_validation_tests {
    use super::*;

    fn input(server_url: &str, auth_type: &str, credential: Option<&str>) -> ConnectionInput {
        ConnectionInput {
            display_name: "Jev".into(),
            description: None,
            server_url: server_url.into(),
            auth_type: auth_type.into(),
            credential: credential.map(ToString::to_string),
        }
    }

    #[test]
    fn builtin_jev_requires_a_bearer_credential() {
        let policy = crate::platform::ssrf::SsrfPolicy::default();

        let with_key = validate_input(
            &policy,
            &input("builtin://jev", "bearer", Some("ts_live_abc")),
        )
        .expect("bearer is required and present");
        assert_eq!(with_key.2.scheme(), "builtin");
        assert_eq!(with_key.2.as_str(), "builtin://jev");

        let without_key = validate_input(&policy, &input("builtin://jev", "bearer", None))
            .expect_err("bearer requires a credential");
        assert!(without_key.to_string().contains("credential"));

        let with_none = validate_input(&policy, &input("builtin://jev", "none", None))
            .expect_err("builtin needs bearer");
        assert!(with_none.to_string().contains("bearer"), "{with_none}");
    }

    #[test]
    fn builtin_urls_other_than_jev_are_unknown() {
        let policy = crate::platform::ssrf::SsrfPolicy::default();
        let error = validate_input(&policy, &input("builtin://mystery", "bearer", Some("k")))
            .expect_err("unknown builtin server");
        assert!(
            error.to_string().contains("unknown builtin server"),
            "{error}"
        );
    }

    #[test]
    fn https_servers_keep_the_existing_rules() {
        let policy = crate::platform::ssrf::SsrfPolicy::default();
        assert!(validate_input(&policy, &input("https://example.com/mcp", "none", None)).is_ok());
        // The SSRF policy still applies to non-builtin URLs.
        let error = validate_input(&policy, &input("https://127.0.0.1/mcp", "none", None))
            .expect_err("loopback urls stay blocked");
        assert!(
            matches!(error, ConnectionError::Ssrf(_)),
            "ssrf still enforced: {error}"
        );
    }
}
