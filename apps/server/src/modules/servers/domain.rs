//! Virtual server domain: entities, naming rules, schema fingerprints,
//! and change classification (ADR-0007).

use serde_json::Value;
use sha2::Digest;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Entities
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct VirtualServer {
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
}

/// A stored capability mapping. The immutable routing key is
/// `(connection_id, upstream_name)`; the client-facing label is `public_name`.
/// Routing never derives from the public name alone (ADR-0007).
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct Mapping {
    pub id: Uuid,
    pub virtual_server_id: Uuid,
    pub owner_user_id: Uuid,
    pub connection_id: Uuid,
    pub capability_kind: String,
    pub upstream_name: String,
    pub public_name: String,
    pub enabled: bool,
    pub requires_confirmation: bool,
    pub timeout_ms: Option<i32>,
    pub maximum_request_bytes: Option<i64>,
    pub maximum_response_bytes: Option<i64>,
    pub policy_config: Value,
    pub accepted_schema_fingerprint: Option<String>,
    pub last_seen_schema_fingerprint: Option<String>,
    pub accepted_input_schema: Option<Value>,
    pub stale_reason: Option<String>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub updated_at: time::OffsetDateTime,
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum VirtualServerError {
    #[error("invalid input: {0}")]
    Validation(String),
    #[error("resource not found")]
    NotFound,
    #[error("uniqueness conflict")]
    Duplicate,
    #[error("upstream connection does not satisfy the mapping prerequisites: {0}")]
    UpstreamPrerequisite(String),
    #[error("database error")]
    Database(#[from] sqlx::Error),
}

impl From<VirtualServerError> for crate::platform::ApiError {
    fn from(err: VirtualServerError) -> Self {
        use crate::platform::ApiError;
        match &err {
            VirtualServerError::Validation(m) => ApiError::validation(m.clone()),
            VirtualServerError::NotFound => ApiError::not_found(),
            VirtualServerError::Duplicate => {
                ApiError::conflict("a resource with that name already exists".to_string())
            }
            VirtualServerError::UpstreamPrerequisite(m) => ApiError::validation(m.clone()),
            VirtualServerError::Database(e) => ApiError::internal(format!("database error: {e}")),
        }
    }
}

impl From<crate::modules::connections::domain::ConnectionError> for VirtualServerError {
    fn from(err: crate::modules::connections::domain::ConnectionError) -> Self {
        use crate::modules::connections::domain::ConnectionError;
        match err {
            ConnectionError::NotFound => VirtualServerError::NotFound,
            ConnectionError::Duplicate => VirtualServerError::Duplicate,
            ConnectionError::Validation(m) => VirtualServerError::Validation(m),
            ConnectionError::Upstream(m) => VirtualServerError::UpstreamPrerequisite(m),
            ConnectionError::Ssrf(m) => {
                VirtualServerError::UpstreamPrerequisite(format!("connection rejected: {m}"))
            }
            ConnectionError::Database(e) => VirtualServerError::Database(e),
        }
    }
}

// ---------------------------------------------------------------------------
// Public naming rules (ADR-0007)
// ---------------------------------------------------------------------------

/// Names the protocol itself claims downstream; aliases must never shadow them.
pub const RESERVED_PUBLIC_NAMES: [&str; 12] = [
    "initialize",
    "ping",
    "shutdown",
    "notifications",
    "sampling",
    "completion",
    "logging",
    "roots",
    "resources",
    "prompts",
    "tools",
    "gateos",
];

/// Validated, stable alias/public-name rules:
/// - 1..=64 chars, ASCII `[a-z0-9_-]`, must start and end with `[a-z0-9]`
/// - no case folding (two-cased inputs are rejected rather than silently
///   collapsing — normalization must never merge distinct names silently)
/// - user aliases may not contain `__` (the global `{slug}__{tool}`
///   separator); auto-generated namespaced defaults (below) are exempt
/// - rejects the reserved protocol names and names that collapse to them
pub fn validate_alias(input: &str) -> Result<String, VirtualServerError> {
    validate_alias_inner(input, false)
}

/// Grammar check for auto-generated `{connection_slug}__{upstream_name}`
/// defaults: same charset rules, but the separator is expected there.
pub fn validate_default_name(input: &str) -> Result<String, VirtualServerError> {
    validate_alias_inner(input, true)
}

fn validate_alias_inner(input: &str, allow_separator: bool) -> Result<String, VirtualServerError> {
    let max_len = if allow_separator { 200 } else { 64 };
    let name = input.trim();
    if name.is_empty() || name.len() > max_len {
        return Err(VirtualServerError::Validation(format!(
            "public name must be 1-{max_len} characters"
        )));
    }
    // Underscore/hyphen runs are allowed inside names, but an explicit user
    // alias may not shadow the global `{slug}__{tool}` separator grammar.
    if name.contains("__") {
        let tool_part = name.split("__").nth(1).unwrap_or("");
        if !allow_separator {
            return Err(VirtualServerError::Validation(
                "public name must not contain '__' (reserved separator)".into(),
            ));
        }
        if tool_part.is_empty() || !tool_part.contains(|c: char| c.is_ascii_alphanumeric()) {
            return Err(VirtualServerError::Validation(
                "generated namespace name has an empty upstream part".into(),
            ));
        }
    }
    let mut chars = name.chars();
    let first = chars.next().expect("non-empty checked above");
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return Err(VirtualServerError::Validation(
            "public name must start with a lowercase letter or digit".into(),
        ));
    }
    for c in chars {
        if !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
            return Err(VirtualServerError::Validation(
                "public name may contain only lowercase letters, digits, '_' and '-'".into(),
            ));
        }
    }
    let last = name.chars().last().expect("non-empty checked above");
    if !(last.is_ascii_lowercase() || last.is_ascii_digit()) {
        return Err(VirtualServerError::Validation(
            "public name must end with a lowercase letter or digit".into(),
        ));
    }
    let lowered = name.to_ascii_lowercase();
    if RESERVED_PUBLIC_NAMES.contains(&lowered.as_str()) {
        return Err(VirtualServerError::Validation(format!(
            "public name '{name}' is reserved by the MCP protocol"
        )));
    }
    Ok(name.to_string())
}

/// Deterministic default alias for a selected upstream capability: reuse the
/// existing connection-namespace grammar (`{connection-slug}__{tool}`) so
/// names carry provenance and survive upstream metadata renames.
pub fn default_public_name(connection_slug: &str, upstream_name: &str) -> String {
    crate::modules::connections::domain::gateway_tool_name(connection_slug, upstream_name)
}

/// Connection slug for a virtual-server alias. Diverges from
/// `connections::domain::slug_from_display_name` intentionally: virtual
/// server slugs are owner-unique namespace keys, not display names.
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_underscore = false;
    for c in input.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_underscore = false;
        } else if !last_underscore {
            out.push('_');
            last_underscore = true;
        }
        if out.len() >= 40 {
            break;
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "virtual-server".to_string()
    } else {
        trimmed.to_string()
    }
}

// ---------------------------------------------------------------------------
// Schema fingerprints and change classification (deterministic)
// ---------------------------------------------------------------------------

/// Canonical fingerprint over the identity-bearing parts of an upstream
/// capability: its name plus its input schema. Descriptions and titles are
/// deliberately excluded (cosmetic changes never disable a mapping).
pub fn capability_fingerprint(upstream_name: &str, input_schema: &Value) -> String {
    let canonical = serde_json::json!({ "name": upstream_name, "inputSchema": input_schema });
    let bytes = serde_json::to_vec(&canonical)
        .unwrap_or_else(|_| serde_json::json!({}).to_string().into_bytes());
    format!("{:x}", sha2::Sha256::digest(&bytes))
}

/// Deterministic classification between the accepted fingerprint and the
/// current one. Jev must never bypass this; it can only annotate the result.
pub enum SchemaChange {
    /// Same fingerprint: the mapping stays serving as-is.
    Cosmetic,
    /// Structural difference: mapping must stop serving until re-accepted.
    Incompatible(SchemaChangeReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaChangeReason {
    SchemaChanged,
    UpstreamMissing,
}

pub fn classify_change(accepted: Option<&str>, current: Option<&str>) -> SchemaChange {
    match (accepted, current) {
        (Some(a), Some(c)) if a == c => SchemaChange::Cosmetic,
        (Some(_), Some(_)) => SchemaChange::Incompatible(SchemaChangeReason::SchemaChanged),
        // accepted known, current missing → upstream capability vanished
        (Some(_), None) => SchemaChange::Incompatible(SchemaChangeReason::UpstreamMissing),
        // never accepted (legacy rows) → treat present as consistent
        (None, Some(_)) => SchemaChange::Cosmetic,
        (None, None) => SchemaChange::Incompatible(SchemaChangeReason::UpstreamMissing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aliases_accept_valid_names() {
        assert_eq!(validate_alias("search_code").unwrap(), "search_code");
        assert_eq!(validate_alias("a").unwrap(), "a");
        assert_eq!(validate_alias("9lives").unwrap(), "9lives");
        assert_eq!(validate_alias("user-notes_2").unwrap(), "user-notes_2");
    }

    #[test]
    fn aliases_reject_bad_shapes_and_do_not_silently_normalize() {
        // Uppercase is rejected, not silently lowercased (no silent collapse).
        assert!(validate_alias("SearchCode").is_err());
        // Interior whitespace is rejected (edge whitespace is trimmed, which
        // is a bounded, documented normalization).
        assert!(validate_alias("lead ing").is_err());
        assert!(validate_alias("-leading").is_err());
        assert!(validate_alias("trailing-").is_err());
        assert!(validate_alias("has space").is_err());
        assert!(validate_alias("").is_err());
        assert!(validate_alias(&"x".repeat(65)).is_err());
        assert!(validate_alias("a__b").is_err());
    }

    #[test]
    fn aliases_reject_reserved_protocol_names() {
        for reserved in ["initialize", "ping", "tools", "notifications", "gateos"] {
            assert!(
                validate_alias(reserved).is_err(),
                "{reserved} must be rejected"
            );
        }
    }

    #[test]
    fn slugify_is_deterministic_and_bounded() {
        assert_eq!(slugify("Engineering Workspace"), "engineering_workspace");
        assert_eq!(slugify("---"), "virtual-server");
        assert!(slugify(&"a".repeat(100)).len() <= 40);
    }

    #[test]
    fn fingerprints_cover_name_and_schema_only() {
        let schema = json!({ "type": "object", "properties": { "q": { "type": "string" } } });
        let a = capability_fingerprint("search", &schema);
        // Description/spec metadata in the tool entry never shifts the fingerprint.
        assert_eq!(a, capability_fingerprint("search", &schema));
        assert_ne!(
            a,
            capability_fingerprint("search_other", &schema),
            "name is part of the identity"
        );
        assert_ne!(
            a,
            capability_fingerprint(
                "search",
                &json!({ "type": "object", "properties": { "q": { "type": "number" } } })
            ),
            "input schema is part of the identity"
        );
    }

    #[test]
    fn classification_is_deterministic() {
        let f = "aa".to_string();
        let g = "bb".to_string();
        assert!(matches!(
            classify_change(Some(&f), Some(&f)),
            SchemaChange::Cosmetic
        ));
        assert!(matches!(
            classify_change(Some(&f), Some(&g)),
            SchemaChange::Incompatible(SchemaChangeReason::SchemaChanged)
        ));
        assert!(matches!(
            classify_change(Some(&f), None),
            SchemaChange::Incompatible(SchemaChangeReason::UpstreamMissing)
        ));
        assert!(matches!(
            classify_change(None, Some(&f)),
            SchemaChange::Cosmetic
        ));
        assert!(matches!(
            classify_change(None, None),
            SchemaChange::Incompatible(SchemaChangeReason::UpstreamMissing)
        ));
    }
}
