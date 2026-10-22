//! Connections infrastructure: PostgreSQL repository + upstream MCP client + provider OAuth.

pub mod mcp_client;
pub mod oauth;

use sqlx::PgPool;
use uuid::Uuid;

use super::domain::Connection;

/// Repositories are owner-scoped by construction (ADR-0004): every function
/// takes the owner user id and every query filters or inserts it.
#[allow(clippy::too_many_arguments)] // explicit INSERT column list, self-documenting
pub async fn insert(
    pool: &PgPool,
    owner_user_id: Uuid,
    slug: &str,
    display_name: &str,
    description: Option<&str>,
    server_url: &str,
    auth_type: &str,
    transport_type: &str,
) -> Result<Connection, sqlx::Error> {
    sqlx::query_as::<_, Connection>(
        "INSERT INTO mcp_connections \
         (owner_user_id, slug, display_name, description, server_url, auth_type, transport_type) \
         VALUES ($1, $2, $3, $4, $5, $6, $7) \
         RETURNING id, owner_user_id, slug, display_name, description, server_url, \
                   transport_type, auth_type, status, enabled, last_connected_at, \
                   last_test_at, last_test_ok, created_at, updated_at",
    )
    .bind(owner_user_id)
    .bind(slug)
    .bind(display_name)
    .bind(description)
    .bind(server_url)
    .bind(auth_type)
    .bind(transport_type)
    .fetch_one(pool)
    .await
}

/// Loads a connection entity for an owner (used by the gateway + tests).
pub async fn entity_for_owner(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
) -> Result<Option<Connection>, sqlx::Error> {
    find_owned(pool, owner_user_id, id).await
}

// ---------------------------------------------------------------------------
// Provider OAuth authorization flows (short-lived, single-use)
// ---------------------------------------------------------------------------

#[derive(Debug, sqlx::FromRow)]
pub struct ProviderFlowRow {
    pub user_id: Uuid,
    pub connection_id: Uuid,
    pub code_verifier: String,
    pub client_id: String,
    pub client_secret_envelope: Option<String>,
    pub redirect_uri: String,
    pub token_endpoint: String,
}

#[allow(clippy::too_many_arguments)] // explicit INSERT column list, self-documenting
pub async fn save_provider_flow(
    pool: &PgPool,
    user_id: Uuid,
    connection_id: Uuid,
    state_hash: &str,
    code_verifier: &str,
    client_id: &str,
    client_secret_envelope: Option<&str>,
    redirect_uri: &str,
    authorization_endpoint: &str,
    token_endpoint: &str,
    scope: Option<&str>,
    ttl: std::time::Duration,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO provider_oauth_flows \
         (user_id, connection_id, state_hash, code_verifier, client_id, client_secret_envelope, \
          redirect_uri, authorization_endpoint, token_endpoint, scope, expires_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, now() + make_interval(secs => $11))",
    )
    .bind(user_id)
    .bind(connection_id)
    .bind(state_hash)
    .bind(code_verifier)
    .bind(client_id)
    .bind(client_secret_envelope)
    .bind(redirect_uri)
    .bind(authorization_endpoint)
    .bind(token_endpoint)
    .bind(scope)
    .bind(ttl.as_secs() as f64)
    .execute(pool)
    .await?;
    Ok(())
}

/// Consumes the flow row for a state (single-use; expired flows never return).
pub async fn take_provider_flow(
    pool: &PgPool,
    state_hash: &str,
) -> Result<Option<ProviderFlowRow>, sqlx::Error> {
    sqlx::query_as::<_, ProviderFlowRow>(
        "DELETE FROM provider_oauth_flows WHERE state_hash = $1 AND expires_at > now() \
         RETURNING user_id, connection_id, code_verifier, client_id, client_secret_envelope, \
                   redirect_uri, token_endpoint",
    )
    .bind(state_hash)
    .fetch_optional(pool)
    .await
}

/// Whether a slug is already taken by another connection of the owner.
pub async fn find_slug_conflict(
    pool: &PgPool,
    owner_user_id: Uuid,
    slug: &str,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM mcp_connections WHERE owner_user_id = $1 AND slug = $2")
        .bind(owner_user_id)
        .bind(slug)
        .fetch_optional(pool)
        .await
}

pub async fn list_for_owner(
    pool: &PgPool,
    owner_user_id: Uuid,
) -> Result<Vec<Connection>, sqlx::Error> {
    sqlx::query_as::<_, Connection>(
        "SELECT id, owner_user_id, slug, display_name, description, server_url, \
                transport_type, auth_type, status, enabled, last_connected_at, \
                last_test_at, last_test_ok, created_at, updated_at \
         FROM mcp_connections WHERE owner_user_id = $1 ORDER BY created_at DESC",
    )
    .bind(owner_user_id)
    .fetch_all(pool)
    .await
}

/// Ownership-enforced fetch: a foreign connection id is indistinguishable from
/// a missing one (returns None on both).
pub async fn find_owned(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
) -> Result<Option<Connection>, sqlx::Error> {
    sqlx::query_as::<_, Connection>(
        "SELECT id, owner_user_id, slug, display_name, description, server_url, \
                transport_type, auth_type, status, enabled, last_connected_at, \
                last_test_at, last_test_ok, created_at, updated_at \
         FROM mcp_connections WHERE id = $1 AND owner_user_id = $2",
    )
    .bind(id)
    .bind(owner_user_id)
    .fetch_optional(pool)
    .await
}

pub struct UpdateSet<'a> {
    pub display_name: &'a str,
    pub description: Option<&'a str>,
    pub server_url: &'a str,
    pub auth_type: &'a str,
    /// Recomputed from the new server_url on every update, so switching a
    /// connection between builtin:// and an https:// endpoint keeps the
    /// transport honest.
    pub transport_type: &'a str,
}

pub async fn update(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
    set: UpdateSet<'_>,
) -> Result<Option<Connection>, sqlx::Error> {
    sqlx::query_as::<_, Connection>(
        "UPDATE mcp_connections SET display_name = $3, description = $4, server_url = $5, \
         auth_type = $6, transport_type = $7, updated_at = now() \
         WHERE id = $1 AND owner_user_id = $2 \
         RETURNING id, owner_user_id, slug, display_name, description, server_url, \
                   transport_type, auth_type, status, enabled, last_connected_at, \
                   last_test_at, last_test_ok, created_at, updated_at",
    )
    .bind(id)
    .bind(owner_user_id)
    .bind(set.display_name)
    .bind(set.description)
    .bind(set.server_url)
    .bind(set.auth_type)
    .bind(set.transport_type)
    .fetch_optional(pool)
    .await
}

pub async fn delete(pool: &PgPool, owner_user_id: Uuid, id: Uuid) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM mcp_connections WHERE id = $1 AND owner_user_id = $2")
        .bind(id)
        .bind(owner_user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn set_enabled(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
    enabled: bool,
) -> Result<Option<Connection>, sqlx::Error> {
    sqlx::query_as::<_, Connection>(
        "UPDATE mcp_connections SET enabled = $3, status = $4, updated_at = now() \
         WHERE id = $1 AND owner_user_id = $2 \
         RETURNING id, owner_user_id, slug, display_name, description, server_url, \
                   transport_type, auth_type, status, enabled, last_connected_at, \
                   last_test_at, last_test_ok, created_at, updated_at",
    )
    .bind(id)
    .bind(owner_user_id)
    .bind(enabled)
    .bind(if enabled { "active" } else { "disabled" })
    .fetch_optional(pool)
    .await
}

pub async fn record_test_result(
    pool: &PgPool,
    owner_user_id: Uuid,
    id: Uuid,
    ok: bool,
    connected: bool,
) -> Result<Option<Connection>, sqlx::Error> {
    sqlx::query_as::<_, Connection>(
        "UPDATE mcp_connections SET last_test_at = now(), last_test_ok = $3, \
         last_connected_at = CASE WHEN $4 THEN now() ELSE last_connected_at END, \
         updated_at = now() \
         WHERE id = $1 AND owner_user_id = $2 \
         RETURNING id, owner_user_id, slug, display_name, description, server_url, \
                   transport_type, auth_type, status, enabled, last_connected_at, \
                   last_test_at, last_test_ok, created_at, updated_at",
    )
    .bind(id)
    .bind(owner_user_id)
    .bind(ok)
    .bind(connected)
    .fetch_optional(pool)
    .await
}

// ---------------------------------------------------------------------------
// Connection credentials (AES-256-GCM ciphertext; 1:1 with connections)
// ---------------------------------------------------------------------------

pub async fn upsert_credential(
    pool: &PgPool,
    connection_id: Uuid,
    ciphertext: &str,
    key_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO connection_credentials (connection_id, ciphertext, key_id) \
         VALUES ($1, $2, $3) \
         ON CONFLICT (connection_id) DO UPDATE SET ciphertext = EXCLUDED.ciphertext, \
         key_id = EXCLUDED.key_id, updated_at = now()",
    )
    .bind(connection_id)
    .bind(ciphertext)
    .bind(key_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_credential(pool: &PgPool, connection_id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM connection_credentials WHERE connection_id = $1")
        .bind(connection_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn credential_for_owner(
    pool: &PgPool,
    owner_user_id: Uuid,
    connection_id: Uuid,
) -> Result<Option<(String, String)>, sqlx::Error> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT c.ciphertext, c.key_id FROM connection_credentials c \
         JOIN mcp_connections m ON m.id = c.connection_id \
         WHERE c.connection_id = $1 AND m.owner_user_id = $2",
    )
    .bind(connection_id)
    .bind(owner_user_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}
