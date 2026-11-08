//! Identity infrastructure: PostgreSQL repositories for users, sessions and
//! OAuth flow state, plus the OIDC client re-export.

pub mod oidc;

use time::OffsetDateTime;
use uuid::Uuid;

use super::domain::{IdentityError, User};

// ---------------------------------------------------------------------------
// Users
// ---------------------------------------------------------------------------

pub async fn upsert_google_user(
    pool: &sqlx::PgPool,
    subject: &str,
    email: &str,
    email_verified: bool,
    name: Option<&str>,
    picture: Option<&str>,
) -> Result<User, IdentityError> {
    let mut tx = pool.begin().await?;

    // Find or create the external identity (stable key: provider + subject).
    let existing_user: Option<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM external_identities WHERE provider = 'google' AND subject = $1",
    )
    .bind(subject)
    .fetch_optional(&mut *tx)
    .await?;

    let user = if let Some(user_id) = existing_user {
        sqlx::query_as::<_, User>(
            "UPDATE users SET display_name = COALESCE($2, display_name), \
             avatar_url = COALESCE($3, avatar_url), updated_at = now() \
             WHERE id = $1 RETURNING id, email, display_name, avatar_url, created_at",
        )
        .bind(user_id)
        .bind(name)
        .bind(picture)
        .fetch_one(&mut *tx)
        .await?
    } else {
        let display_name = name
            .map(str::to_string)
            .unwrap_or_else(|| email.split('@').next().unwrap_or(email).to_string());

        // Email is display data, not identity (ADR-0002); a unique violation here
        // means the same email is claimed by another Google account — rejected.
        sqlx::query_as::<_, User>(
            "INSERT INTO users (email, display_name, avatar_url) VALUES ($1, $2, $3) \
             RETURNING id, email, display_name, avatar_url, created_at",
        )
        .bind(email)
        .bind(&display_name)
        .bind(picture)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(db) if db.is_unique_violation() => IdentityError::EmailConflict,
            _ => IdentityError::Database(e),
        })?
    };

    sqlx::query(
        "INSERT INTO external_identities (user_id, provider, subject, email, email_verified) \
         VALUES ($1, 'google', $2, $3, $4) \
         ON CONFLICT (provider, subject) DO UPDATE SET email = EXCLUDED.email, \
         email_verified = EXCLUDED.email_verified",
    )
    .bind(user.id)
    .bind(subject)
    .bind(email)
    .bind(email_verified)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(user)
}

// ---------------------------------------------------------------------------
// Browser sessions
// ---------------------------------------------------------------------------

pub async fn create_session(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    token_hash: &str,
    user_agent: Option<&str>,
    ttl: std::time::Duration,
) -> Result<(), IdentityError> {
    let expires_at = OffsetDateTime::now_utc() + ttl;
    sqlx::query(
        "INSERT INTO browser_sessions (user_id, token_hash, user_agent, expires_at) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(user_id)
    .bind(token_hash)
    .bind(user_agent)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// Full user record for a live session (used by GET /api/v1/me and the auth extractor).
pub async fn resolve_session_user(
    pool: &sqlx::PgPool,
    token_hash: &str,
) -> Result<Option<User>, IdentityError> {
    let row = sqlx::query_as::<_, User>(
        "SELECT u.id, u.email, u.display_name, u.avatar_url, u.created_at \
         FROM browser_sessions s JOIN users u ON u.id = s.user_id \
         WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND s.expires_at > now()",
    )
    .bind(token_hash)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

/// Revokes one session (logout). Revoked sessions must also be expired for
/// double protection.
pub async fn revoke_session(pool: &sqlx::PgPool, token_hash: &str) -> Result<(), IdentityError> {
    sqlx::query(
        "UPDATE browser_sessions SET revoked_at = now() \
         WHERE token_hash = $1 AND revoked_at IS NULL",
    )
    .bind(token_hash)
    .execute(pool)
    .await?;
    Ok(())
}

/// Revokes all sessions for a user ("sign out everywhere").
pub async fn revoke_all_sessions(pool: &sqlx::PgPool, user_id: Uuid) -> Result<u64, IdentityError> {
    let result = sqlx::query(
        "UPDATE browser_sessions SET revoked_at = now() \
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

// ---------------------------------------------------------------------------
// OAuth flow state (single-use, short TTL)
// ---------------------------------------------------------------------------

#[derive(Debug, sqlx::FromRow)]
pub struct OAuthFlowState {
    pub id: Uuid,
    pub state: String,
    pub pkce_verifier: String,
    pub nonce: String,
    pub redirect_to: Option<String>,
}

pub async fn save_flow_state(
    pool: &sqlx::PgPool,
    state: &str,
    pkce_verifier: &str,
    nonce: &str,
    redirect_to: Option<&str>,
    ttl: std::time::Duration,
) -> Result<Uuid, IdentityError> {
    let expires_at = OffsetDateTime::now_utc() + ttl;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO oauth_states (state, pkce_verifier, nonce, redirect_to, expires_at) \
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(state)
    .bind(pkce_verifier)
    .bind(nonce)
    .bind(redirect_to)
    .bind(expires_at)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

/// Loads the flow state referenced by the flow cookie and deletes it
/// (single-use). The caller then compares the `state` query parameter against
/// the stored CSRF value.
pub async fn take_flow_state(
    pool: &sqlx::PgPool,
    flow_id: Uuid,
) -> Result<Option<OAuthFlowState>, IdentityError> {
    let row = sqlx::query_as::<_, OAuthFlowState>(
        "DELETE FROM oauth_states WHERE id = $1 AND expires_at > now() \
         RETURNING id, state, pkce_verifier, nonce, redirect_to",
    )
    .bind(flow_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

// ---------------------------------------------------------------------------
// CLI loopback login codes (single-use, short TTL, PKCE-bound)
// ---------------------------------------------------------------------------

pub async fn save_cli_code(
    pool: &sqlx::PgPool,
    code_hash: &str,
    user_id: Uuid,
    code_challenge: &str,
    ttl: std::time::Duration,
) -> Result<(), IdentityError> {
    let expires_at = OffsetDateTime::now_utc() + ttl;
    // Opportunistic cleanup keeps the table bounded without a background job.
    sqlx::query("DELETE FROM cli_login_codes WHERE expires_at <= now()")
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO cli_login_codes (code_hash, user_id, code_challenge, expires_at) \
         VALUES ($1, $2, $3, $4)",
    )
    .bind(code_hash)
    .bind(user_id)
    .bind(code_challenge)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// Deletes and returns a live code (single-use): `(user_id, code_challenge)`.
pub async fn take_cli_code(
    pool: &sqlx::PgPool,
    code_hash: &str,
) -> Result<Option<(Uuid, String)>, IdentityError> {
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "DELETE FROM cli_login_codes WHERE code_hash = $1 AND expires_at > now() \
         RETURNING user_id, code_challenge",
    )
    .bind(code_hash)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}
