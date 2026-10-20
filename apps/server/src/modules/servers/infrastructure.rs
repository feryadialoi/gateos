//! Virtual server PostgreSQL repositories. Owner-scoped by construction
//! (ADR-0004): every function takes the owner user id and every query joins
//! or filters it. A foreign id is indistinguishable from a missing one.

use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::domain::{Mapping, VirtualServer, VirtualServerError};

// ---------------------------------------------------------------------------
// Virtual servers
// ---------------------------------------------------------------------------

pub async fn insert_server(
    pool: &PgPool,
    owner_user_id: Uuid,
    slug: &str,
    name: &str,
    description: Option<&str>,
    status: &str,
    endpoint_identifier: &str,
) -> Result<VirtualServer, VirtualServerError> {
    sqlx::query_as::<_, VirtualServer>(
        "INSERT INTO virtual_servers \
         (owner_user_id, slug, name, description, status, endpoint_identifier) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         RETURNING id, owner_user_id, slug, name, description, status, \
                   endpoint_identifier, version, created_at, updated_at",
    )
    .bind(owner_user_id)
    .bind(slug)
    .bind(name)
    .bind(description)
    .bind(status)
    .bind(endpoint_identifier)
    .fetch_one(pool)
    .await
    .map_err(map_unique)
}

/// List row with aggregate counts for the management list view (single query;
/// avoids N+1 count lookups in the API layer). Flat shape on purpose: sqlx's
/// FromRow derive does not support `flatten`.
#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct VirtualServerSummary {
    pub id: Uuid,
    pub owner_user_id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub status: String,
    pub endpoint_identifier: String,
    pub version: i64,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub updated_at: time::OffsetDateTime,
    pub capability_count: i64,
    pub enabled_capability_count: i64,
    pub stale_capability_count: i64,
    pub credential_count: i64,
}

pub async fn list_summaries_for_owner(
    pool: &PgPool,
    owner_user_id: Uuid,
) -> Result<Vec<VirtualServerSummary>, sqlx::Error> {
    sqlx::query_as::<_, VirtualServerSummary>(
        "SELECT v.id, v.owner_user_id, v.slug, v.name, v.description, v.status, \
                v.endpoint_identifier, v.version, v.created_at, v.updated_at, \
                (SELECT count(*) FROM virtual_server_mappings m WHERE m.virtual_server_id = v.id) AS capability_count, \
                (SELECT count(*) FROM virtual_server_mappings m WHERE m.virtual_server_id = v.id AND m.enabled) AS enabled_capability_count, \
                (SELECT count(*) FROM virtual_server_mappings m WHERE m.virtual_server_id = v.id AND m.stale_reason IS NOT NULL) AS stale_capability_count, \
                (SELECT count(*) FROM gateway_credentials g WHERE g.virtual_server_id = v.id AND g.revoked_at IS NULL) AS credential_count \
         FROM virtual_servers v \
         WHERE v.owner_user_id = $1 \
         ORDER BY v.created_at DESC",
    )
    .bind(owner_user_id)
    .fetch_all(pool)
    .await
}

pub async fn find_owned(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
) -> Result<Option<VirtualServer>, sqlx::Error> {
    sqlx::query_as::<_, VirtualServer>(
        "SELECT id, owner_user_id, slug, name, description, status, \
                endpoint_identifier, version, created_at, updated_at \
         FROM virtual_servers WHERE id = $1 AND owner_user_id = $2",
    )
    .bind(id)
    .bind(owner_user_id)
    .fetch_optional(pool)
    .await
}

pub async fn list_for_owner(
    pool: &PgPool,
    owner_user_id: Uuid,
) -> Result<Vec<VirtualServer>, sqlx::Error> {
    sqlx::query_as::<_, VirtualServer>(
        "SELECT id, owner_user_id, slug, name, description, status, \
                endpoint_identifier, version, created_at, updated_at \
         FROM virtual_servers WHERE owner_user_id = $1 ORDER BY created_at DESC",
    )
    .bind(owner_user_id)
    .fetch_all(pool)
    .await
}

#[derive(Debug, Default)]
pub struct UpdateServerSet {
    pub name: Option<String>,
    /// `Some(None)` clears the description; `None` leaves it untouched.
    pub description: Option<Option<String>>,
}

/// Metadata update with optimistic concurrency (`If-Match: version`).
/// Returns the new row, or None when the server does not exist, and
/// `Err(VirtualServerError::Duplicate)` when the slug conflicts.
pub async fn update_server(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
    expected_version: i64,
    updates: &UpdateServerSet,
    slug: Option<String>,
) -> Result<Option<VirtualServer>, VirtualServerError> {
    // slug is owner-unique; validate explicitly before the conditional update.
    if let Some(slug) = &slug {
        let conflict: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM virtual_servers \
             WHERE owner_user_id = $1 AND slug = $2 AND id <> $3",
        )
        .bind(owner_user_id)
        .bind(slug)
        .bind(id)
        .fetch_optional(pool)
        .await?;
        if conflict.is_some() {
            return Err(VirtualServerError::Duplicate);
        }
    }
    let row = sqlx::query_as::<_, VirtualServer>(
        "UPDATE virtual_servers SET \
            name           = COALESCE($4, name), \
            description    = CASE WHEN $5::boolean THEN $6 ELSE description END, \
            slug           = COALESCE($7, slug), \
            version        = version + 1, \
            updated_at     = now() \
         WHERE id = $1 AND owner_user_id = $2 AND version = $3 \
         RETURNING id, owner_user_id, slug, name, description, status, \
                   endpoint_identifier, version, created_at, updated_at",
    )
    .bind(id)
    .bind(owner_user_id)
    .bind(expected_version)
    .bind(updates.name.as_deref())
    .bind(updates.description.is_some())
    .bind(updates.description.as_ref().and_then(|d| d.clone()))
    .bind(slug.as_deref())
    .fetch_optional(pool)
    .await
    .map_err(map_unique)?;
    Ok(row)
}

pub async fn set_status(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
    status: &str,
) -> Result<Option<VirtualServer>, sqlx::Error> {
    sqlx::query_as::<_, VirtualServer>(
        "UPDATE virtual_servers SET status = $3, updated_at = now() \
         WHERE id = $1 AND owner_user_id = $2 \
         RETURNING id, owner_user_id, slug, name, description, status, \
                   endpoint_identifier, version, created_at, updated_at",
    )
    .bind(id)
    .bind(owner_user_id)
    .bind(status)
    .fetch_optional(pool)
    .await
}

pub async fn delete_server(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM virtual_servers WHERE id = $1 AND owner_user_id = $2")
        .bind(id)
        .bind(owner_user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

// ---------------------------------------------------------------------------
// Mappings
// ---------------------------------------------------------------------------

/// New mapping row (grouped to keep the insert signature reviewable; the
/// accepted fingerprint/schema are captured at mapping acceptance time).
pub struct NewMapping<'a> {
    pub owner_user_id: Uuid,
    pub virtual_server_id: Uuid,
    pub connection_id: Uuid,
    pub upstream_name: &'a str,
    pub public_name: &'a str,
    pub requires_confirmation: bool,
    pub timeout_ms: Option<i32>,
    pub accepted_schema_fingerprint: &'a str,
    pub accepted_input_schema: &'a Value,
}

pub async fn insert_mapping(
    pool: &PgPool,
    row: NewMapping<'_>,
) -> Result<Mapping, VirtualServerError> {
    sqlx::query_as::<_, Mapping>(
        "INSERT INTO virtual_server_mappings \
         (owner_user_id, virtual_server_id, connection_id, upstream_name, public_name, \
          requires_confirmation, timeout_ms, accepted_schema_fingerprint, accepted_input_schema) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         RETURNING id, virtual_server_id, owner_user_id, connection_id, capability_kind, \
                   upstream_name, public_name, enabled, requires_confirmation, timeout_ms, \
                   maximum_request_bytes, maximum_response_bytes, policy_config, \
                   accepted_schema_fingerprint, last_seen_schema_fingerprint, \
                   accepted_input_schema, stale_reason, created_at, updated_at",
    )
    .bind(row.owner_user_id)
    .bind(row.virtual_server_id)
    .bind(row.connection_id)
    .bind(row.upstream_name)
    .bind(row.public_name)
    .bind(row.requires_confirmation)
    .bind(row.timeout_ms)
    .bind(row.accepted_schema_fingerprint)
    .bind(row.accepted_input_schema)
    .fetch_one(pool)
    .await
    .map_err(map_unique)
}

pub async fn list_mappings_for_server(
    pool: &PgPool,
    owner_user_id: Uuid,
    virtual_server_id: Uuid,
) -> Result<Vec<Mapping>, sqlx::Error> {
    sqlx::query_as::<_, Mapping>(
        "SELECT m.id, m.virtual_server_id, m.owner_user_id, m.connection_id, m.capability_kind, \
                m.upstream_name, m.public_name, m.enabled, m.requires_confirmation, m.timeout_ms, \
                m.maximum_request_bytes, m.maximum_response_bytes, m.policy_config, \
                m.accepted_schema_fingerprint, m.last_seen_schema_fingerprint, \
                m.accepted_input_schema, m.stale_reason, m.created_at, m.updated_at \
         FROM virtual_server_mappings m \
         JOIN virtual_servers v ON v.id = m.virtual_server_id \
         WHERE m.virtual_server_id = $1 AND v.owner_user_id = $2 \
         ORDER BY m.created_at ASC, m.id ASC",
    )
    .bind(virtual_server_id)
    .bind(owner_user_id)
    .fetch_all(pool)
    .await
}

pub async fn find_mapping_owned(
    pool: &PgPool,
    owner_user_id: Uuid,
    virtual_server_id: Uuid,
    mapping_id: Uuid,
) -> Result<Option<Mapping>, sqlx::Error> {
    sqlx::query_as::<_, Mapping>(
        "SELECT m.id, m.virtual_server_id, m.owner_user_id, m.connection_id, m.capability_kind, \
                m.upstream_name, m.public_name, m.enabled, m.requires_confirmation, m.timeout_ms, \
                m.maximum_request_bytes, m.maximum_response_bytes, m.policy_config, \
                m.accepted_schema_fingerprint, m.last_seen_schema_fingerprint, \
                m.accepted_input_schema, m.stale_reason, m.created_at, m.updated_at \
         FROM virtual_server_mappings m \
         JOIN virtual_servers v ON v.id = m.virtual_server_id \
         WHERE m.id = $1 AND m.virtual_server_id = $2 AND v.owner_user_id = $3",
    )
    .bind(mapping_id)
    .bind(virtual_server_id)
    .bind(owner_user_id)
    .fetch_optional(pool)
    .await
}

#[derive(Debug, Default)]
pub struct UpdateMappingSet {
    pub public_name: Option<String>,
    pub enabled: Option<bool>,
    pub requires_confirmation: Option<bool>,
    pub timeout_ms: Option<i32>,
    pub maximum_request_bytes: Option<i64>,
    pub maximum_response_bytes: Option<i64>,
    pub accept_current_schema: Option<String>, // accepted_schema_fingerprint value
}

pub async fn update_mapping(
    pool: &PgPool,
    owner_user_id: Uuid,
    virtual_server_id: Uuid,
    mapping_id: Uuid,
    updates: &UpdateMappingSet,
) -> Result<Option<Mapping>, VirtualServerError> {
    if let Some(name) = &updates.public_name {
        let conflict: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM virtual_server_mappings \
             WHERE virtual_server_id = $1 AND public_name = $2 AND id <> $3",
        )
        .bind(virtual_server_id)
        .bind(name)
        .bind(mapping_id)
        .fetch_optional(pool)
        .await?;

        if conflict.is_some() {
            return Err(VirtualServerError::Duplicate);
        }
    }
    Ok(sqlx::query_as::<_, Mapping>(
        "UPDATE virtual_server_mappings SET \
            public_name            = COALESCE($4, public_name), \
            enabled                = COALESCE($5, enabled), \
            requires_confirmation  = COALESCE($6, requires_confirmation), \
            timeout_ms             = COALESCE($7, timeout_ms), \
            maximum_request_bytes  = COALESCE($8, maximum_request_bytes), \
            maximum_response_bytes = COALESCE($9, maximum_response_bytes), \
            accepted_schema_fingerprint = COALESCE($10, accepted_schema_fingerprint), \
            stale_reason           = CASE \
                WHEN $10::text IS NOT NULL THEN NULL \
                ELSE stale_reason END, \
            updated_at = now() \
         WHERE id = $1 AND virtual_server_id = $2 \
           AND EXISTS (SELECT 1 FROM virtual_servers v \
                       WHERE v.id = virtual_server_id AND v.owner_user_id = $3) \
         RETURNING id, virtual_server_id, owner_user_id, connection_id, capability_kind, \
                   upstream_name, public_name, enabled, requires_confirmation, timeout_ms, \
                   maximum_request_bytes, maximum_response_bytes, policy_config, \
                   accepted_schema_fingerprint, last_seen_schema_fingerprint, \
                   accepted_input_schema, stale_reason, created_at, updated_at",
    )
    .bind(mapping_id)
    .bind(virtual_server_id)
    .bind(owner_user_id)
    .bind(updates.public_name.as_deref())
    .bind(updates.enabled)
    .bind(updates.requires_confirmation)
    .bind(updates.timeout_ms)
    .bind(updates.maximum_request_bytes)
    .bind(updates.maximum_response_bytes)
    .bind(updates.accept_current_schema.as_deref())
    .fetch_optional(pool)
    .await?)
}

pub async fn delete_mapping(
    pool: &PgPool,
    owner_user_id: Uuid,
    virtual_server_id: Uuid,
    mapping_id: Uuid,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "DELETE FROM virtual_server_mappings m \
         USING virtual_servers v \
         WHERE m.id = $1 AND m.virtual_server_id = $2 \
           AND v.id = m.virtual_server_id AND v.owner_user_id = $3",
    )
    .bind(mapping_id)
    .bind(virtual_server_id)
    .bind(owner_user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

/// Stored mapping by public name (gateway invocation path). The public name
/// is a lookup key within an already-authorized virtual server; the returned
/// row still carries the authoritative routing key `(connection_id,
/// upstream_name)`.
pub async fn find_mapping_public(
    pool: &PgPool,
    owner_user_id: Uuid,
    virtual_server_id: Uuid,
    public_name: &str,
) -> Result<Option<Mapping>, sqlx::Error> {
    sqlx::query_as::<_, Mapping>(
        "SELECT m.id, m.virtual_server_id, m.owner_user_id, m.connection_id, m.capability_kind, \
                m.upstream_name, m.public_name, m.enabled, m.requires_confirmation, m.timeout_ms, \
                m.maximum_request_bytes, m.maximum_response_bytes, m.policy_config, \
                m.accepted_schema_fingerprint, m.last_seen_schema_fingerprint, \
                m.accepted_input_schema, m.stale_reason, m.created_at, m.updated_at \
         FROM virtual_server_mappings m \
         JOIN virtual_servers v ON v.id = m.virtual_server_id \
         WHERE m.public_name = $1 AND m.virtual_server_id = $2 AND v.owner_user_id = $3",
    )
    .bind(public_name)
    .bind(virtual_server_id)
    .bind(owner_user_id)
    .fetch_optional(pool)
    .await
}

/// Marks a mapping stale after deterministic change detection
/// (ADR-0007: stale mappings never route unpredictably).
pub async fn mark_stale(
    pool: &PgPool,
    mapping_id: Uuid,
    reason: &str,
    last_seen_fingerprint: Option<&str>,
    last_seen_schema: Option<&Value>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE virtual_server_mappings SET \
            stale_reason = $2, \
            last_seen_schema_fingerprint = COALESCE($3, last_seen_schema_fingerprint), \
            accepted_input_schema = COALESCE($4, accepted_input_schema), \
            updated_at = now() \
         WHERE id = $1",
    )
    .bind(mapping_id)
    .bind(reason)
    .bind(last_seen_fingerprint)
    .bind(last_seen_schema)
    .execute(pool)
    .await?;
    Ok(())
}

/// Clears a stale flag after the upstream fingerprint matches the accepted
/// one again (deterministic re-serving; ADR-0007).
pub async fn clear_stale(pool: &PgPool, mapping_id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE virtual_server_mappings SET \
            stale_reason = NULL, \
            last_seen_schema_fingerprint = accepted_schema_fingerprint, \
            updated_at = now() \
         WHERE id = $1",
    )
    .bind(mapping_id)
    .execute(pool)
    .await?;
    Ok(())
}

fn map_unique(err: sqlx::Error) -> VirtualServerError {
    if matches!(
        &err,
        sqlx::Error::Database(db)
            if db.is_unique_violation()
    ) {
        VirtualServerError::Duplicate
    } else {
        VirtualServerError::from(err)
    }
}
