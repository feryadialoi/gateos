//! Serde helpers: `time`'s default serde output for timestamps is a numeric
//! tuple/`array` envelope, which no API consumer can parse. The OpenAPI
//! contract declares timestamps as RFC 3339 strings — these serializers
//! enforce that at the DTO boundary. The audit module keeps its own
//! precomputed `String` because its `created_at` doubles as a pagination
//! cursor; everything new should use these.

use serde::Serializer;

pub fn rfc3339<S>(t: &time::OffsetDateTime, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let formatted = t
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(serde::ser::Error::custom)?;
    serializer.serialize_str(&formatted)
}

pub fn rfc3339_opt<S>(t: &Option<time::OffsetDateTime>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    match t {
        Some(t) => rfc3339(t, serializer),
        None => serializer.serialize_none(),
    }
}
