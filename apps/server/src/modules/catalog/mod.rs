//! Catalog module: capability snapshots per connection (latest per connection).

use crate::modules::connections::domain::gateway_tool_name;
use serde_json::Value;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct SnapshotRow {
    pub connection_id: Uuid,
    pub server_name: Option<String>,
    pub server_version: Option<String>,
    pub protocol_version: Option<String>,
    pub tools: serde_json::Value,
    pub captured_at: OffsetDateTime,
}

/// Stores a new snapshot and prunes older ones (latest-per-connection policy).
pub async fn store_snapshot(
    pool: &PgPool,
    connection_id: Uuid,
    server_name: Option<&str>,
    server_version: Option<&str>,
    protocol_version: Option<&str>,
    tools: Value,
) -> Result<OffsetDateTime, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM capability_snapshots WHERE connection_id = $1")
        .bind(connection_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO capability_snapshots \
         (connection_id, server_name, server_version, protocol_version, tools) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(connection_id)
    .bind(server_name)
    .bind(server_version)
    .bind(protocol_version)
    .bind(tools)
    .execute(&mut *tx)
    .await?;
    let captured_at: OffsetDateTime =
        sqlx::query_scalar("SELECT now()::timestamptz").fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(captured_at)
}

/// Latest snapshot for an owner-owned connection (None if never discovered).
pub async fn latest_for_owner(
    pool: &PgPool,
    owner_user_id: Uuid,
    connection_id: Uuid,
) -> Result<Option<SnapshotRow>, sqlx::Error> {
    sqlx::query_as::<_, SnapshotRow>(
        "SELECT s.connection_id, s.server_name, s.server_version, s.protocol_version, \
                s.tools, s.captured_at \
         FROM capability_snapshots s \
         JOIN mcp_connections m ON m.id = s.connection_id \
         WHERE s.connection_id = $1 AND m.owner_user_id = $2",
    )
    .bind(connection_id)
    .bind(owner_user_id)
    .fetch_optional(pool)
    .await
}

/// Aggregated tool entries across all enabled connections of a user, newest
/// snapshot per connection. Used by the explorer UI and gateway tools/list.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AggregatedTool {
    pub connection_id: Uuid,
    pub connection_slug: String,
    pub connection_name: String,
    pub gateway_tool_name: String,
    pub tool_name: String,
    pub title: Option<String>,
    pub description: String,
    pub input_schema: Value,
}

pub async fn aggregated_tools_for_owner(
    pool: &PgPool,
    owner_user_id: Uuid,
) -> Result<Vec<AggregatedTool>, sqlx::Error> {
    let rows: Vec<(Uuid, String, String, serde_json::Value)> = sqlx::query_as(
        "SELECT s.connection_id, m.slug, m.display_name, s.tools \
         FROM capability_snapshots s \
         JOIN mcp_connections m ON m.id = s.connection_id \
         WHERE m.owner_user_id = $1 AND m.enabled = TRUE \
         ORDER BY m.created_at ASC",
    )
    .bind(owner_user_id)
    .fetch_all(pool)
    .await?;

    let mut out = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (connection_id, slug, display_name, tools) in rows {
        let tools_iter = tools
            .as_array()
            .cloned()
            .unwrap_or_default();
        for tool in tools_iter {
            let name = tool
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                continue;
            }
            // Deterministic dedupe: ordered by (connection created_at, tool order) —
            // first occurrence wins; later duplicates get a numbered suffix.
            let mut gateway_name = gateway_tool_name(&slug, &name);
            let mut n = 1u64;
            while seen.contains(&gateway_name) {
                // keep within the MCP tool-name length constraint
                let suffix = format!("_{}", n);
                let trimmed_len = name.len().min(64 - suffix.len());
                gateway_name = format!(
                    "{}{}{}",
                    gateway_tool_name(&slug, ""),
                    name.chars().take(trimmed_len).collect::<String>(),
                    suffix
                );
                n += 1;
            }
            seen.insert(gateway_name.clone());
            out.push(AggregatedTool {
                connection_id,
                connection_slug: slug.clone(),
                connection_name: display_name.clone(),
                gateway_tool_name: gateway_name,
                tool_name: name,
                title: tool
                    .get("title")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                description: tool
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                input_schema: tool
                    .get("inputSchema")
                    .cloned()
                    .or_else(|| tool.get("input_schema").cloned())
                    .unwrap_or(serde_json::json!({ "type": "object" })),
            });
        }
    }
    Ok(out)
}
