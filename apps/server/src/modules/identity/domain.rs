//! Identity domain types.

use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, FromRow, serde::Serialize)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub created_at: time::OffsetDateTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Google,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
        }
    }
}

/// Claims extracted from a validated ID token (issuer/audience/expiration and
/// signature are verified by the OIDC library before these are produced).
#[derive(Debug, Clone)]
pub struct ValidatedIdentity {
    pub provider: Provider,
    pub subject: String,
    pub email: String,
    pub email_verified: bool,
    pub name: Option<String>,
    pub picture: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("invalid or expired login flow")]
    InvalidFlow,
    #[error("authentication failed")]
    AuthFailed(String),
    #[error("email already in use")]
    EmailConflict,
    #[error("database error")]
    Database(#[from] sqlx::Error),
}

impl From<IdentityError> for crate::platform::ApiError {
    fn from(err: IdentityError) -> Self {
        use crate::platform::{ApiError, api_error::ApiErrorCode};
        match &err {
            IdentityError::InvalidFlow => ApiError::new(
                axum::http::StatusCode::UNAUTHORIZED,
                ApiErrorCode::Unauthorized,
                "invalid or expired login flow",
            ),
            IdentityError::AuthFailed(_) => ApiError::new(
                axum::http::StatusCode::UNAUTHORIZED,
                ApiErrorCode::Unauthorized,
                "authentication failed",
            ),
            IdentityError::EmailConflict => ApiError::conflict("email already in use"),
            IdentityError::Database(e) => ApiError::internal(format!("database error: {e}")),
        }
    }
}
