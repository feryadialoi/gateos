//! Audit module: append-only event recording and owner-scoped querying.
//! Rules: `detail` never contains secrets, tokens, or tool arguments (PLAN §7.1).

pub mod interfaces;

use crate::platform::db::{self, Db};
use serde_json::Value;
use time::OffsetDateTime;
use uuid::Uuid;

pub struct AuditEvent {
    pub id: Uuid,
    pub action: String,
    pub resource_type: Option<String>,
    pub resource_id: Option<Uuid>,
    pub detail: Value,
    pub created_at: OffsetDateTime,
}

/// One audit row as returned from SQL.
type AuditRow = (
    Uuid,
    String,
    Option<String>,
    Option<Uuid>,
    Value,
    OffsetDateTime,
);

/// Records an audit event. Fire-and-forget semantics: failures are logged, never
/// propagated to the business flow (observability must not break the transaction).
pub async fn record(
    pool: &Db,
    user_id: Option<Uuid>,
    action: &str,
    resource_type: Option<&str>,
    resource_id: Option<Uuid>,
    detail: Value,
) {
    // `now()` and not the column default: SQLite's default has milliseconds only, and
    // paging needs events that follow each other quickly to have different times.
    let result = db::query(
        "INSERT INTO audit_events (user_id, action, resource_type, resource_id, detail, created_at) \
         VALUES ($1, $2, $3, $4, $5, now())",
    )
    .bind(user_id)
    .bind(action)
    .bind(resource_type)
    .bind(resource_id)
    .bind(detail)
    .execute(pool)
    .await;

    if let Err(e) = result {
        tracing::warn!(error = %e, %action, "audit event insert failed");
    }
}

#[derive(serde::Serialize)]
pub struct AuditEventView {
    pub id: Uuid,
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<Uuid>,
    pub detail: Value,
    pub created_at: String,
}

/// Lists the caller's audit events, newest first; page size bounded to 100.
/// `cursor` is the `created_at` (RFC3339) of the last event on the previous page.
pub async fn list_for_user(
    pool: &Db,
    user_id: Uuid,
    limit: i64,
    cursor: Option<OffsetDateTime>,
) -> Result<(Vec<AuditEventView>, Option<String>), sqlx::Error> {
    let fetch = limit.clamp(1, 100) + 1;

    let rows: Vec<AuditRow> = match cursor {
        Some(after_or_equal) => {
            db::query_as(
                "SELECT id, action, resource_type, resource_id, detail, created_at \
                 FROM audit_events WHERE user_id = $1 AND created_at < $2 \
                 ORDER BY created_at DESC LIMIT $3",
            )
            .bind(user_id)
            .bind(after_or_equal)
            .bind(fetch)
            .fetch_all(pool)
            .await?
        }
        None => {
            db::query_as(
                "SELECT id, action, resource_type, resource_id, detail, created_at \
                 FROM audit_events WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2",
            )
            .bind(user_id)
            .bind(fetch)
            .fetch_all(pool)
            .await?
        }
    };

    let mut next_cursor: Option<String> = None;
    let items: Vec<AuditEventView> = if rows.len() as i64 > fetch - 1 {
        let page: Vec<_> = rows.into_iter().take((fetch - 1) as usize).collect();
        if let Some(last) = page.last() {
            next_cursor = Some(format_rfc3339(last.5));
        }
        page.into_iter().map(event_view).collect()
    } else {
        rows.into_iter().map(event_view).collect()
    };

    Ok((items, next_cursor))
}

/// Response shape for GET /api/v1/activity.
#[derive(serde::Serialize)]
pub struct ActivityPage {
    pub items: Vec<AuditEventView>,
    pub next_cursor: Option<String>,
}

fn format_rfc3339(t: OffsetDateTime) -> String {
    t.format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn event_view(
    (id, action, resource_type, resource_id, detail, created_at): AuditRow,
) -> AuditEventView {
    AuditEventView {
        id,
        action,
        resource_type,
        resource_id,
        detail,
        created_at: format_rfc3339(created_at),
    }
}
