//! Virtual server application service: lifecycle, capability mappings,
//! scoped credential management, gateway resolution, and change handling.
//!
//! Authorization rule (ADR-0007): every query path passes through the owner
//! user id; a client-supplied id never establishes ownership.

use sqlx::PgPool;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

use super::domain::{
    Mapping, SchemaChange, SchemaChangeReason, VirtualServer, VirtualServerError,
    capability_fingerprint, classify_change, default_public_name, validate_alias,
};
use super::infrastructure as repo;
use crate::modules::audit;
use crate::modules::connections::application::ConnectionsService;
use crate::modules::connections::domain::Connection;

const ENDPOINT_ATTEMPTS: usize = 5;

/// A upstream tool tuple as returned by the connections service: (name,
/// title, description, input schema).
type ToolEntry = (String, Option<String>, String, serde_json::Value);

pub struct VirtualServersService {
    pool: PgPool,
    connections: Arc<ConnectionsService>,
    gateway_credentials: Arc<crate::modules::credentials::GatewayCredentialService>,
    public_mcp_base_url: String,
}

// ---------------------------------------------------------------------------
// Inputs / views
// ---------------------------------------------------------------------------

#[derive(Debug, serde::Deserialize)]
pub struct VirtualServerInput {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub slug: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
pub struct VirtualServerUpdateInput {
    #[serde(default)]
    pub name: Option<String>,
    /// Double option distinguishes "field omitted" from "explicit null":
    /// null clears the description.
    #[serde(default, deserialize_with = "deserialize_present")]
    pub description: Option<Option<String>>,
    #[serde(default)]
    pub slug: Option<String>,
}

fn deserialize_present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, serde::Deserialize)]
pub struct MappingInput {
    pub connection_id: Uuid,
    pub upstream_name: String,
    #[serde(default)]
    pub public_name: Option<String>,
    #[serde(default)]
    pub requires_confirmation: Option<bool>,
    #[serde(default)]
    pub timeout_ms: Option<i32>,
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct MappingUpdateInput {
    #[serde(default)]
    pub public_name: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub requires_confirmation: Option<bool>,
    #[serde(default)]
    pub timeout_ms: Option<i32>,
    #[serde(default)]
    pub maximum_request_bytes: Option<i64>,
    #[serde(default)]
    pub maximum_response_bytes: Option<i64>,
    #[serde(default)]
    pub accept_schema_change: Option<bool>,
}

#[derive(Debug, serde::Serialize)]
pub struct VirtualCredentialCreated {
    #[serde(flatten)]
    pub credential: crate::modules::credentials::GatewayCredential,
    pub token: String,
    pub setup: SetupInstructions,
}

#[derive(Debug, serde::Serialize)]
pub struct SetupInstructions {
    pub mcp_url: String,
    #[serde(rename = "mcpServers")]
    pub mcp_servers: serde_json::Value,
}

/// Mapping row enriched with connection provenance and the current upstream
/// fingerprint (schema-change review surface).
#[derive(Debug, serde::Serialize)]
pub struct MappingView {
    #[serde(flatten)]
    pub mapping: Mapping,
    pub connection_name: String,
    pub connection_slug: String,
    pub connection_enabled: bool,
    pub title: Option<String>,
    pub description: Option<String>,
    pub current_input_schema: Option<serde_json::Value>,
    pub current_schema_fingerprint: Option<String>,
    pub tool_entry_missing: bool,
}

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

impl VirtualServersService {
    pub fn new(
        pool: PgPool,
        connections: Arc<ConnectionsService>,
        gateway_credentials: Arc<crate::modules::credentials::GatewayCredentialService>,
        public_mcp_base_url: String,
    ) -> Self {
        Self {
            pool,
            connections,
            gateway_credentials,
            public_mcp_base_url: public_mcp_base_url.trim_end_matches('/').to_string(),
        }
    }

    // -----------------------------------------------------------------------
    // Server lifecycle
    // -----------------------------------------------------------------------

    pub async fn create(
        &self,
        owner_user_id: Uuid,
        input: VirtualServerInput,
    ) -> Result<VirtualServer, VirtualServerError> {
        let name = input.name.trim();
        if name.is_empty() || name.len() > 100 {
            return Err(VirtualServerError::Validation(
                "name must be 1-100 characters".into(),
            ));
        }
        if input.description.as_deref().is_some_and(|d| d.len() > 500) {
            return Err(VirtualServerError::Validation(
                "description must be at most 500 characters".into(),
            ));
        }
        let slug = match input.slug.as_deref().map(str::trim) {
            Some(explicit) if !explicit.is_empty() => {
                if explicit.len() < 3 || explicit.len() > 40 {
                    return Err(VirtualServerError::Validation(
                        "slug must be 3-40 characters".into(),
                    ));
                }
                if !explicit
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
                {
                    return Err(VirtualServerError::Validation(
                        "slug may contain only lowercase letters, digits, '_' and '-'".into(),
                    ));
                }
                explicit.to_string()
            }
            _ => super::domain::slugify(name),
        };

        let mut last_err = None;
        for _ in 0..ENDPOINT_ATTEMPTS {
            let token = crate::platform::crypto::generate_token("");
            let endpoint = format!("vs_{}", token.chars().take(12).collect::<String>());
            match repo::insert_server(
                &self.pool,
                owner_user_id,
                &slug,
                name,
                input.description.as_deref(),
                "draft",
                &endpoint,
            )
            .await
            {
                Ok(server) => {
                    audit::record(
                        &self.pool,
                        Some(owner_user_id),
                        "virtual_server.created",
                        Some("virtual_server"),
                        Some(server.id),
                        serde_json::json!({ "slug": server.slug }),
                    )
                    .await;
                    return Ok(server);
                }
                Err(VirtualServerError::Duplicate) => {
                    // An endpoint-prefix collision is retried; a slug or name
                    // collision is a real conflict and must surface.
                    let already: Option<Uuid> = sqlx::query_scalar(
                        "SELECT id FROM virtual_servers \
                         WHERE owner_user_id = $1 AND (slug = $2 OR name = $3)",
                    )
                    .bind(owner_user_id)
                    .bind(&slug)
                    .bind(name)
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(VirtualServerError::from)?;
                    if already.is_some() {
                        return Err(VirtualServerError::Duplicate);
                    }
                    last_err = Some(VirtualServerError::Duplicate);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last_err.unwrap_or(VirtualServerError::Validation(
            "could not allocate a unique endpoint id".into(),
        )))
    }

    pub async fn list(
        &self,
        owner_user_id: Uuid,
    ) -> Result<Vec<VirtualServer>, VirtualServerError> {
        Ok(repo::list_for_owner(&self.pool, owner_user_id).await?)
    }

    /// List view rows with capability/credential counts (single query).
    pub async fn list_summaries(
        &self,
        owner_user_id: Uuid,
    ) -> Result<Vec<repo::VirtualServerSummary>, VirtualServerError> {
        Ok(repo::list_summaries_for_owner(&self.pool, owner_user_id).await?)
    }

    pub async fn get(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
    ) -> Result<VirtualServer, VirtualServerError> {
        repo::find_owned(&self.pool, owner_user_id, id)
            .await?
            .ok_or(VirtualServerError::NotFound)
    }

    /// Optimistic concurrency: `If-Match: <version>` must match the stored
    /// version; a mismatch surfaces as Duplicate (-> 409 conflict envelope).
    pub async fn update(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
        expected_version: i64,
        input: VirtualServerUpdateInput,
    ) -> Result<VirtualServer, VirtualServerError> {
        if input.name.as_deref().is_some_and(|n| n.trim().len() > 100) {
            return Err(VirtualServerError::Validation(
                "name must be at most 100 characters".into(),
            ));
        }
        if input
            .description
            .as_ref()
            .and_then(|d| d.as_deref())
            .is_some_and(|d| d.len() > 500)
        {
            return Err(VirtualServerError::Validation(
                "description must be at most 500 characters".into(),
            ));
        }
        let updates = repo::UpdateServerSet {
            name: input
                .name
                .as_deref()
                .map(str::trim)
                .map(ToString::to_string),
            description: input.description,
        };
        let updated = repo::update_server(
            &self.pool,
            owner_user_id,
            id,
            expected_version,
            &updates,
            input.slug,
        )
        .await?
        .ok_or(VirtualServerError::Duplicate)?;
        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.updated",
            Some("virtual_server"),
            Some(id),
            serde_json::json!({}),
        )
        .await;
        Ok(updated)
    }

    pub async fn delete(&self, owner_user_id: Uuid, id: Uuid) -> Result<(), VirtualServerError> {
        self.get(owner_user_id, id).await?;
        repo::delete_server(&self.pool, owner_user_id, id).await?;
        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.deleted",
            Some("virtual_server"),
            Some(id),
            serde_json::json!({}),
        )
        .await;
        Ok(())
    }

    pub async fn activate(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
    ) -> Result<VirtualServer, VirtualServerError> {
        let server = self.get(owner_user_id, id).await?;
        if server.status == "active" {
            return Ok(server);
        }
        let validation = self.validate(owner_user_id, id).await?;
        if !validation.ok {
            let codes = validation
                .issues
                .iter()
                .filter_map(|i| i.get("code"))
                .map(|c| c.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(VirtualServerError::Validation(format!(
                "activation blocked by configuration issues: {codes}"
            )));
        }
        let activated = repo::set_status(&self.pool, owner_user_id, id, "active")
            .await?
            .ok_or(VirtualServerError::NotFound)?;
        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.activated",
            Some("virtual_server"),
            Some(id),
            serde_json::json!({ "version": activated.version }),
        )
        .await;
        Ok(activated)
    }

    pub async fn disable(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
    ) -> Result<VirtualServer, VirtualServerError> {
        let disabled = repo::set_status(&self.pool, owner_user_id, id, "disabled")
            .await?
            .ok_or(VirtualServerError::NotFound)?;
        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.disabled",
            Some("virtual_server"),
            Some(id),
            serde_json::json!({}),
        )
        .await;
        Ok(disabled)
    }

    // -----------------------------------------------------------------------
    // Capabilities / mappings
    // -----------------------------------------------------------------------

    /// Enriched mappings with upstream provenance and the current snapshot
    /// fingerprint per mapping, ordered deterministically (created_at asc).
    pub async fn mapping_views(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
    ) -> Result<Vec<MappingView>, VirtualServerError> {
        // Foreign/missing servers are indistinguishable from absent (404),
        // including for the list path (e2e: guessed ids must not return 200).
        self.get(owner_user_id, vs_id).await?;
        let mappings = repo::list_mappings_for_server(&self.pool, owner_user_id, vs_id).await?;
        if mappings.is_empty() {
            return Ok(Vec::new());
        }
        // Distinct referenced connections, fetched owner-scoped via the
        // connections service (never trust a user-supplied id for tenancy).
        let mut connection_rows: HashMap<Uuid, Connection> = HashMap::new();
        let mut snapshot: HashMap<Uuid, Vec<ToolEntry>> = HashMap::new();
        for mapping in &mappings {
            if connection_rows.contains_key(&mapping.connection_id) {
                continue;
            }
            let connection = self
                .connections
                .get_domain(&self.pool, owner_user_id, mapping.connection_id)
                .await?
                .ok_or(VirtualServerError::NotFound)?;
            let entries = self
                .connections
                .catalog_entries(owner_user_id, &connection)
                .await
                .unwrap_or_default();
            connection_rows.insert(mapping.connection_id, connection);
            snapshot.insert(mapping.connection_id, entries);
        }

        let mut views = Vec::new();
        for mapping in mappings {
            let connection = connection_rows
                .get(&mapping.connection_id)
                .cloned()
                .ok_or(VirtualServerError::NotFound)?;
            let entries = snapshot
                .get(&mapping.connection_id)
                .cloned()
                .unwrap_or_default();
            let entry = entries
                .iter()
                .find(|(name, _, _, _)| name == &mapping.upstream_name);
            let fingerprint = entry
                .as_ref()
                .map(|(name, _, _, schema)| capability_fingerprint(name, schema));
            views.push(MappingView {
                connection_name: connection.display_name,
                connection_slug: connection.slug,
                connection_enabled: connection.enabled,
                title: entry.as_ref().and_then(|(_, title, _, _)| title.clone()),
                description: entry.as_ref().map(|(_, _, desc, _)| desc.clone()),
                current_input_schema: entry.as_ref().map(|(_, _, _, schema)| schema.clone()),
                current_schema_fingerprint: fingerprint,
                tool_entry_missing: entry.is_none(),
                mapping,
            });
        }
        Ok(views)
    }

    pub async fn add_mapping(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
        input: MappingInput,
    ) -> Result<Mapping, VirtualServerError> {
        self.get(owner_user_id, vs_id).await?;
        let upstream_name = input.upstream_name.trim().to_string();
        if upstream_name.is_empty() || upstream_name.len() > 512 {
            return Err(VirtualServerError::Validation(
                "upstream name must be 1-512 characters".into(),
            ));
        }
        let connection = self
            .connections
            .get_domain(&self.pool, owner_user_id, input.connection_id)
            .await?
            .ok_or(VirtualServerError::NotFound)?;
        if !connection.enabled {
            return Err(VirtualServerError::UpstreamPrerequisite(
                "the upstream connection is disabled; enable it before adding capabilities".into(),
            ));
        }

        // Current schema from the authoritative live-first path; the schema is
        // captured at mapping acceptance time (ADR-0007 \"stale never routes\").
        let entries = self
            .connections
            .catalog_entries(owner_user_id, &connection)
            .await
            .map_err(|e| {
                VirtualServerError::UpstreamPrerequisite(format!(
                    "could not read current capabilities of the upstream connection: {e}"
                ))
            })?;
        let entry = entries
            .iter()
            .find(|(name, _, _, _)| name == &upstream_name)
            .cloned()
            .ok_or_else(|| {
                VirtualServerError::UpstreamPrerequisite(format!(
                    "capability '{upstream_name}' does not exist on the connection snapshot; refresh the connection"
                ))
            })?;
        let (_, title, description, input_schema) = &entry;
        let fingerprint = capability_fingerprint(&upstream_name, input_schema);

        // The generated `{slug}__{tool}` name is legal whether the client
        // omits the field or echoes the prefilled default back; only truly
        // custom names are held to the strict alias grammar (ADR-0007).
        let default_name = default_public_name(&connection.slug, &upstream_name);
        let public_name = match input
            .public_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(explicit) if explicit == default_name => default_name,
            Some(explicit) => validate_alias(explicit)?,
            None => {
                super::domain::validate_default_name(&default_name).map_err(|_| {
                    VirtualServerError::Validation(format!(
                        "the generated namespace name for upstream '{upstream_name}' is invalid (the connection slug or tool name degenerates); provide an explicit alias"
                    ))
                })?;
                default_name
            }
        };

        let mapping = repo::insert_mapping(
            &self.pool,
            repo::NewMapping {
                owner_user_id,
                virtual_server_id: vs_id,
                connection_id: input.connection_id,
                upstream_name: &upstream_name,
                public_name: &public_name,
                requires_confirmation: input.requires_confirmation.unwrap_or(false),
                timeout_ms: input.timeout_ms,
                accepted_schema_fingerprint: &fingerprint,
                accepted_input_schema: input_schema,
            },
        )
        .await?;

        let _ = (title, description);
        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.mapping_added",
            Some("virtual_server_mapping"),
            Some(mapping.id),
            serde_json::json!({
                "virtual_server_id": vs_id,
                "public_name": mapping.public_name,
                "upstream_name": mapping.upstream_name,
            }),
        )
        .await;
        Ok(mapping)
    }

    pub async fn update_mapping(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
        mapping_id: Uuid,
        input: MappingUpdateInput,
    ) -> Result<Mapping, VirtualServerError> {
        self.get(owner_user_id, vs_id).await?;
        let existing = repo::find_mapping_owned(&self.pool, owner_user_id, vs_id, mapping_id)
            .await?
            .ok_or(VirtualServerError::NotFound)?;
        if let Some(name) = &input.public_name {
            // Renaming to the upstream's own generated default is allowed
            // even though it contains the reserved `__` separator; any other
            // `__` name stays a strict-alias rejection.
            if name.trim().contains("__") {
                let connection = self
                    .connections
                    .get_domain(&self.pool, owner_user_id, existing.connection_id)
                    .await?
                    .ok_or(VirtualServerError::NotFound)?;
                let default_name = default_public_name(&connection.slug, &existing.upstream_name);
                if name.trim() != default_name {
                    validate_alias(name)?;
                }
            } else {
                validate_alias(name)?;
            }
        }

        // Schema re-acceptance: the current upstream fingerprint must be
        // visible and the user explicitly accepts it (deterministic; never
        // automatic).
        let accept_current_schema = if input.accept_schema_change == Some(true) {
            let connection = self
                .connections
                .get_domain(&self.pool, owner_user_id, existing.connection_id)
                .await?
                .ok_or(VirtualServerError::NotFound)?;
            let entries = self
                .connections
                .catalog_entries(owner_user_id, &connection)
                .await
                .map_err(|e| {
                    VirtualServerError::UpstreamPrerequisite(format!(
                        "could not verify the current upstream schema: {e}"
                    ))
                })?;
            let entry = entries
                .iter()
                .find(|(name, _, _, _)| name == &existing.upstream_name)
                .cloned()
                .ok_or_else(|| {
                    VirtualServerError::UpstreamPrerequisite(
                        "the upstream capability is no longer present; it cannot be re-accepted"
                            .into(),
                    )
                })?;
            Some(capability_fingerprint(&existing.upstream_name, &entry.3))
        } else {
            None
        };

        let updates = repo::UpdateMappingSet {
            public_name: input.public_name,
            enabled: input.enabled,
            requires_confirmation: input.requires_confirmation,
            timeout_ms: input.timeout_ms,
            maximum_request_bytes: input.maximum_request_bytes,
            maximum_response_bytes: input.maximum_response_bytes,
            accept_current_schema,
        };
        let updated = repo::update_mapping(&self.pool, owner_user_id, vs_id, mapping_id, &updates)
            .await?
            .ok_or(VirtualServerError::NotFound)?;

        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.mapping_updated",
            Some("virtual_server_mapping"),
            Some(mapping_id),
            serde_json::json!({
                "virtual_server_id": vs_id,
                "accepted_schema_change": input.accept_schema_change == Some(true),
                "enabled": updated.enabled,
            }),
        )
        .await;
        Ok(updated)
    }

    pub async fn remove_mapping(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
        mapping_id: Uuid,
    ) -> Result<(), VirtualServerError> {
        self.get(owner_user_id, vs_id).await?;
        let removed = repo::delete_mapping(&self.pool, owner_user_id, vs_id, mapping_id).await?;
        if !removed {
            return Err(VirtualServerError::NotFound);
        }
        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.mapping_removed",
            Some("virtual_server_mapping"),
            Some(mapping_id),
            serde_json::json!({ "virtual_server_id": vs_id }),
        )
        .await;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Validation + health
    // -----------------------------------------------------------------------

    /// Capability catalog across the owner's enabled connections (picker
    /// source). Snapshot-based for determinism; never references another
    /// user's rows.
    pub async fn eligible_capabilities(
        &self,
        owner_user_id: Uuid,
        vs_id: &Uuid,
        connection_filter: Option<Uuid>,
        search: Option<&str>,
    ) -> Result<Vec<serde_json::Value>, VirtualServerError> {
        self.get(owner_user_id, *vs_id).await?;
        let rows: Vec<(Uuid, String, String, bool, serde_json::Value)> = sqlx::query_as(
            "SELECT m.id, m.display_name, m.slug, m.enabled, s.tools \
             FROM mcp_connections m \
             LEFT JOIN capability_snapshots s ON s.connection_id = m.id \
             WHERE m.owner_user_id = $1 AND m.enabled = TRUE \
               AND ($2::uuid IS NULL OR m.id = $2) \
             ORDER BY m.created_at ASC",
        )
        .bind(owner_user_id)
        .bind(connection_filter)
        .fetch_all(&self.pool)
        .await
        .map_err(VirtualServerError::from)?;

        let lowered_search = search.map(|s| s.trim().to_lowercase());
        let mut out = Vec::new();
        for (connection_id, connection_name, slug, enabled, tools) in rows {
            if !enabled {
                continue;
            }
            for tool in tools.as_array().cloned().unwrap_or_default() {
                let name = tool
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                if name.is_empty() {
                    continue;
                }
                let description = tool
                    .get("description")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                if let Some(search) = &lowered_search
                    && !name.to_lowercase().contains(search)
                    && !description.to_lowercase().contains(search)
                    && !connection_name.to_lowercase().contains(search)
                {
                    continue;
                }
                out.push(serde_json::json!({
                    "connection_id": connection_id,
                    "connection_name": connection_name,
                    "connection_slug": slug,
                    "connection_status": "active",
                    "capability_kind": "tool",
                    "upstream_name": name,
                    "title": tool.get("title"),
                    "description": description,
                    "public_name_default": default_public_name(&slug, name),
                    "upstream_schema": tool
                        .get("inputSchema")
                        .cloned()
                        .or_else(|| tool.get("input_schema").cloned()),
                }));
            }
        }
        Ok(out)
    }

    pub async fn validate(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
    ) -> Result<VirtualServerValidation, VirtualServerError> {
        self.get(owner_user_id, vs_id).await?;
        self.validate_views(&self.mapping_views(owner_user_id, vs_id).await?)
    }

    fn validate_views(
        &self,
        views: &[MappingView],
    ) -> Result<VirtualServerValidation, VirtualServerError> {
        let mut issues = Vec::new();
        for view in views {
            if let Err(e) = super::domain::validate_default_name(&view.mapping.public_name) {
                issues.push(VirtualServerIssue {
                    code: "invalid_alias".into(),
                    message: format!("mapping '{}': {e}", view.mapping.public_name),
                });
            }
            if !view.connection_enabled {
                issues.push(VirtualServerIssue {
                    code: "upstream_connection_disabled".into(),
                    message: format!("upstream connection '{}' is disabled", view.connection_name),
                });
            }
            if view.tool_entry_missing {
                issues.push(VirtualServerIssue {
                    code: "upstream_capability_missing".into(),
                    message: format!(
                        "upstream capability '{}' is not present in '{}'s snapshot; refresh the connection",
                        view.mapping.upstream_name, view.connection_name
                    ),
                });
            }
            if let Some(reason) = view.mapping.stale_reason.as_deref() {
                issues.push(VirtualServerIssue {
                    code: match reason {
                        "schema_changed" => "stale_mapping",
                        _ => "upstream_capability_missing",
                    }
                    .into(),
                    message: format!("mapping '{}' is stale ({reason})", view.mapping.public_name),
                });
            }
        }
        if views.is_empty() {
            issues.push(VirtualServerIssue {
                code: "empty".into(),
                message: "no capabilities selected".into(),
            });
        }
        let enabled = views.iter().filter(|v| v.mapping.enabled).count();
        let stale = views
            .iter()
            .filter(|v| v.mapping.stale_reason.is_some())
            .count();
        let _ = stale;
        Ok(VirtualServerValidation {
            ok: issues.is_empty(),
            issues: issues
                .into_iter()
                .map(|i| serde_json::json!({ "code": i.code, "message": i.message }))
                .collect(),
            counts: serde_json::json!({
                "mappings": views.len(),
                "enabled": enabled,
            }),
        })
    }

    pub async fn health(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
    ) -> Result<serde_json::Value, VirtualServerError> {
        let server = self.get(owner_user_id, vs_id).await?;
        let views = self.mapping_views(owner_user_id, vs_id).await?;

        let mut connections_json = Vec::new();
        let mut seen: HashMap<Uuid, ()> = HashMap::new();
        for view in &views {
            if seen.contains_key(&view.mapping.connection_id) {
                continue;
            }
            seen.insert(view.mapping.connection_id, ());
            let connection = self
                .connections
                .get_domain(&self.pool, owner_user_id, view.mapping.connection_id)
                .await
                .map_err(VirtualServerError::from)?
                .ok_or(VirtualServerError::NotFound)?;
            connections_json.push(serde_json::json!({
                "connection_id": connection.id,
                "display_name": connection.display_name,
                "enabled": connection.enabled,
                "last_test_ok": connection.last_test_ok,
                "last_test_at": connection.last_test_at.map(format_rfc3339),
                "reachable": serde_json::Value::Null,
            }));
        }

        let stale = views
            .iter()
            .filter(|v| v.mapping.stale_reason.is_some())
            .count();
        let disabled_mappings = views.iter().filter(|v| !v.mapping.enabled).count();
        let broken_connections = connections_json
            .iter()
            .any(|c| c.get("enabled").and_then(serde_json::Value::as_bool) == Some(false));
        let status = match server.status.as_str() {
            "draft" => "draft",
            "disabled" => "disabled",
            _ if stale > 0 || disabled_mappings > 0 || broken_connections => "degraded",
            _ => "healthy",
        };

        Ok(serde_json::json!({
            "status": status,
            "connections": connections_json,
            "stale_mappings": stale,
            "disabled_mappings": disabled_mappings,
        }))
    }

    // -----------------------------------------------------------------------
    // Gateway-side resolution (SECURITY-SENSITIVE)
    // -----------------------------------------------------------------------

    /// Endpoint-identifier match for the `/mcp/v/{endpoint}` path. The path is
    /// a lookup key, never an authority: the caller must already hold a
    /// credential scoped to the matching virtual server (ADR-0007).
    pub async fn endpoint_matches(
        &self,
        owner_user_id: Uuid,
        scope: Uuid,
        endpoint: &str,
    ) -> Result<bool, VirtualServerError> {
        let server: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM virtual_servers \
             WHERE id = $1 AND owner_user_id = $2 AND endpoint_identifier = $3",
        )
        .bind(scope)
        .bind(owner_user_id)
        .bind(endpoint)
        .fetch_optional(&self.pool)
        .await
        .map_err(VirtualServerError::from)?;
        Ok(server.is_some())
    }

    /// Protocol discovery for a scoped caller. Only enabled, owned, active,
    /// non-stale mappings of exactly this virtual server are exposed.
    /// Stale mappings are measured against the live-first upstream listing
    /// and marked synchronously (`tool_library_changed`-safe: a stale mapping
    /// can never invoke a different upstream capability, ADR-0007).
    pub async fn visible_tools(
        &self,
        owner_user_id: Uuid,
        scope: Uuid,
    ) -> Result<Vec<DiscoveredTool>, VirtualServerError> {
        let server = self.get(owner_user_id, scope).await?;
        if server.status != "active" {
            // Discovery for an inactive server is a denial, recorded safely.
            audit::record(
                &self.pool,
                Some(owner_user_id),
                "gateway.vs_denied",
                Some("virtual_server"),
                Some(scope),
                serde_json::json!({
                    "reason": "virtual_server_disabled",
                    "phase": "discovery",
                }),
            )
            .await;
            return Ok(Vec::new());
        }

        // 1) Group mappings by connection, owner-checked.
        let mappings = repo::list_mappings_for_server(&self.pool, owner_user_id, scope).await?;
        let mut by_connection: HashMap<Uuid, Vec<Mapping>> = HashMap::new();
        for mapping in &mappings {
            by_connection
                .entry(mapping.connection_id)
                .or_default()
                .push(mapping.clone());
        }

        // 2) Per-connection current state (bounded live attempt, snapshot fallback).
        let mut out: Vec<DiscoveredTool> = Vec::new();
        for (connection_id, mappings) in by_connection {
            let connection = match self
                .connections
                .get_domain(&self.pool, owner_user_id, connection_id)
                .await?
            {
                Some(c) if c.enabled => c,
                _ => {
                    // Disabled upstream: dependent mappings are blocked.
                    continue;
                }
            };
            let entries = match self
                .connections
                .catalog_entries(owner_user_id, &connection)
                .await
            {
                Ok(entries) => entries,
                Err(_) => continue, // upstream unavailable: other connections remain
            };
            let entries_by_name: HashMap<
                String,
                (String, Option<String>, String, serde_json::Value),
            > = entries.into_iter().map(|e| (e.0.clone(), e)).collect();

            for mapping in mappings.iter().filter(|m| m.enabled) {
                let entry = entries_by_name.get(&mapping.upstream_name);
                match entry {
                    Some((_, title, description, schema)) => {
                        let current = capability_fingerprint(&mapping.upstream_name, schema);
                        match classify_change(
                            mapping.accepted_schema_fingerprint.as_deref(),
                            Some(&current),
                        ) {
                            SchemaChange::Cosmetic => {
                                if mapping.stale_reason.is_some() {
                                    // The fingerprint matches the accepted one
                                    // again: deterministic re-serving.
                                    super::infrastructure::clear_stale(&self.pool, mapping.id)
                                        .await?;
                                }
                                out.push(DiscoveredTool {
                                    public_name: mapping.public_name.clone(),
                                    title: title.clone(),
                                    description: description.clone(),
                                    input_schema: schema.clone(),
                                    requires_confirmation: mapping.requires_confirmation,
                                })
                            }
                            SchemaChange::Incompatible(reason) => {
                                super::infrastructure::mark_stale(
                                    &self.pool,
                                    mapping.id,
                                    stale_reason_as_str(reason),
                                    Some(&current),
                                    Some(schema),
                                )
                                .await?;
                            }
                        }
                    }
                    None => {
                        super::infrastructure::mark_stale(
                            &self.pool,
                            mapping.id,
                            "upstream_missing",
                            None,
                            None,
                        )
                        .await?;
                    }
                }
            }
        }
        out.sort_by(|a, b| a.public_name.cmp(&b.public_name));
        Ok(out)
    }

    /// Invocation resolution: principal → authorized virtual server → enabled
    /// enabled mapping → owned and enabled upstream connection. Each step is
    /// enforced server-side; the route returned is the stored immutable
    /// mapping, never parsed from the public name.
    pub async fn resolve_for_call(
        &self,
        owner_user_id: Uuid,
        scope: Uuid,
        public_name: &str,
    ) -> Result<VirtualResolution, VirtualServerError> {
        let server = match self.get(owner_user_id, scope).await {
            Ok(server) => server,
            Err(VirtualServerError::NotFound) => return Ok(VirtualResolution::NotFound),
            Err(e) => return Err(e),
        };
        if server.status != "active" {
            return Ok(VirtualResolution::ServerDisabled);
        }
        let mapping =
            match repo::find_mapping_public(&self.pool, owner_user_id, scope, public_name).await {
                Ok(Some(mapping)) => mapping,
                Ok(None) => return Ok(VirtualResolution::NotFound),
                Err(e) => return Err(VirtualServerError::from(e)),
            };
        if !mapping.enabled {
            return Ok(VirtualResolution::MappingDisabled);
        }
        if mapping.stale_reason.is_some() {
            return Ok(VirtualResolution::MappingStale);
        }
        let connection = match self
            .connections
            .get_domain(&self.pool, owner_user_id, mapping.connection_id)
            .await
        {
            Ok(Some(connection)) => connection,
            Ok(None) => return Ok(VirtualResolution::NotFound),
            Err(_) => return Ok(VirtualResolution::ConnectionUnavailable),
        };
        if !connection.enabled {
            return Ok(VirtualResolution::ConnectionDisabled);
        }
        if mapping.requires_confirmation {
            return Ok(VirtualResolution::RequiresConfirmation);
        }
        Ok(VirtualResolution::Ready(Box::new(VirtualizedCall {
            mapping,
            connection,
        })))
    }

    // -----------------------------------------------------------------------
    // Scoped credentials
    // -----------------------------------------------------------------------

    pub async fn create_scoped_credential(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
        name: &str,
    ) -> Result<VirtualCredentialCreated, VirtualServerError> {
        let server = self.get(owner_user_id, vs_id).await?;
        let (credential, token) = self
            .gateway_credentials
            .create_credential(owner_user_id, name, None, Some(vs_id))
            .await
            .map_err(map_credential)?;
        let mcp_url = format!(
            "{}/mcp/v/{}",
            self.public_mcp_base_url, server.endpoint_identifier
        );
        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.credential_created",
            Some("virtual_server"),
            Some(vs_id),
            serde_json::json!({ "credential_id": credential.id }),
        )
        .await;
        Ok(VirtualCredentialCreated {
            credential,
            token,
            setup: SetupInstructions {
                mcp_url,
                mcp_servers: serde_json::json!({}),
            },
        })
    }

    pub async fn list_scoped_credentials(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
    ) -> Result<Vec<crate::modules::credentials::GatewayCredential>, VirtualServerError> {
        self.get(owner_user_id, vs_id).await?;
        self.gateway_credentials
            .list_for_virtual_server(owner_user_id, vs_id)
            .await
            .map_err(map_credential)
    }

    pub async fn revoke_scoped_credential(
        &self,
        owner_user_id: Uuid,
        vs_id: Uuid,
        credential_id: Uuid,
    ) -> Result<(), VirtualServerError> {
        self.get(owner_user_id, vs_id).await?;
        let revoked = self
            .gateway_credentials
            .revoke_for_virtual_server(owner_user_id, vs_id, credential_id)
            .await
            .map_err(map_credential)?;
        if !revoked {
            return Err(VirtualServerError::NotFound);
        }
        audit::record(
            &self.pool,
            Some(owner_user_id),
            "virtual_server.credential_revoked",
            Some("virtual_server"),
            Some(vs_id),
            serde_json::json!({ "credential_id": credential_id }),
        )
        .await;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Resolution result + validation views
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub enum VirtualResolution {
    NotFound,
    ServerDisabled,
    MappingDisabled,
    MappingStale,
    ConnectionDisabled,
    ConnectionUnavailable,
    RequiresConfirmation,
    /// Boxed: this variant carries the large ready-to-execute payload while
    /// the denial variants are fieldless (clippy::large_enum_variant).
    Ready(Box<VirtualizedCall>),
}

#[derive(Debug)]
pub struct VirtualizedCall {
    pub mapping: Mapping,
    pub connection: Connection,
}

/// Tool entry emitted by virtual-server discovery (MCP tools/list).
#[derive(Debug, Clone, serde::Serialize)]
pub struct DiscoveredTool {
    /// Public alias resolved through the stored mapping, never parsed as truth.
    pub public_name: String,
    pub title: Option<String>,
    pub description: String,
    pub input_schema: serde_json::Value,
    pub requires_confirmation: bool,
}

#[derive(Debug, serde::Serialize)]
pub struct VirtualServerIssue {
    pub code: String,
    pub message: String,
}

#[derive(Debug, serde::Serialize)]
pub struct VirtualServerValidation {
    pub ok: bool,
    pub issues: Vec<serde_json::Value>,
    pub counts: serde_json::Value,
}

fn stale_reason_as_str(reason: SchemaChangeReason) -> &'static str {
    match reason {
        SchemaChangeReason::SchemaChanged => "schema_changed",
        SchemaChangeReason::UpstreamMissing => "upstream_missing",
    }
}

fn format_rfc3339(t: time::OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| t.to_string())
}

fn map_credential(e: crate::modules::credentials::GatewayCredentialsError) -> VirtualServerError {
    match e {
        crate::modules::credentials::GatewayCredentialsError::Validation(m) => {
            VirtualServerError::Validation(m)
        }
        crate::modules::credentials::GatewayCredentialsError::Database(inner) => {
            VirtualServerError::Database(inner)
        }
        other => VirtualServerError::Validation(other.to_string()),
    }
}
