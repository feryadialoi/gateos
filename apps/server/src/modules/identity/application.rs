//! Identity application service: orchestrates the OIDC flow, user provisioning,
//! session lifecycle and audit.

use std::sync::Arc;
use uuid::Uuid;

use crate::platform::db::{self, Db};

use super::domain::{IdentityError, User};
use super::infrastructure as repo;
use super::infrastructure::oidc::LazyOidc;

pub struct IdentityService {
    pool: Db,
    oidc: Arc<LazyOidc>,
    session_ttl: std::time::Duration,
    browser_base_url: url::Url,
}

/// A pending login flow: what the handler persists + where the browser goes.
pub struct PendingLogin {
    /// Random reference to the server-stored flow row; travels in a short-lived cookie.
    pub flow_cookie: String,
    pub authorization_url: url::Url,
}

pub struct LoginOutcome {
    /// Opaque session token (raw); must only travel in an HttpOnly cookie.
    pub session_token: String,
    pub redirect_to: url::Url,
}

impl IdentityService {
    pub fn new(
        pool: Db,
        oidc: Arc<LazyOidc>,
        session_ttl: std::time::Duration,
        browser_base_url: url::Url,
    ) -> Self {
        Self {
            pool,
            oidc,
            session_ttl,
            browser_base_url,
        }
    }

    /// Starts the Google sign-in flow. Only the server stores the PKCE verifier,
    /// nonce and CSRF state; the browser cookie carries a random reference only.
    pub async fn start_login(&self, next: Option<&str>) -> Result<PendingLogin, IdentityError> {
        let oidc = self.oidc.get().await?;
        let flow = oidc.start();

        // Only internal redirect targets; prevents open-redirect abuse.
        let redirect_to = next
            .filter(|n| n.starts_with('/') && !n.starts_with("//"))
            .map(str::to_string);

        let flow_id = repo::save_flow_state(
            &self.pool,
            &flow.csrf_secret,
            &flow.pkce_verifier,
            &flow.nonce_secret,
            redirect_to.as_deref(),
            std::time::Duration::from_secs(600),
        )
        .await?;

        Ok(PendingLogin {
            flow_cookie: flow_id.to_string(),
            authorization_url: flow.authorization_url,
        })
    }

    /// Completes the sign-in flow: single-use state consumption, CSRF state
    /// match, code exchange, ID-token validation, user provisioning, session
    /// issuance.
    pub async fn complete_login(
        &self,
        flow_cookie: Option<&str>,
        state_param: Option<&str>,
        code_param: Option<&str>,
        user_agent: Option<&str>,
        error_param: Option<&str>,
    ) -> Result<LoginOutcome, IdentityError> {
        if let Some(err) = error_param {
            tracing::warn!(provider_error = %err, "oauth provider returned an error");
            return Err(IdentityError::AuthFailed(format!("provider error: {err}")));
        }

        let (code, flow_cookie) = match (code_param, flow_cookie) {
            (Some(code), Some(cookie)) => (code.to_string(), cookie.to_string()),
            _ => return Err(IdentityError::InvalidFlow),
        };

        let flow_id = Uuid::parse_str(&flow_cookie).map_err(|_| IdentityError::InvalidFlow)?;
        let stored = repo::take_flow_state(&self.pool, flow_id)
            .await?
            .ok_or(IdentityError::InvalidFlow)?;

        // CSRF: exact match (via hash comparison) against the stored single-use value.
        let state_ok = match state_param {
            Some(param) => sha256_hex(param) == sha256_hex(&stored.state),
            None => false,
        };
        if !state_ok {
            tracing::warn!("oauth state mismatch");
            return Err(IdentityError::InvalidFlow);
        }

        let oidc = self.oidc.get().await?;
        let completed = oidc
            .complete(&code, &stored.pkce_verifier, &stored.nonce)
            .await?;
        let identity = &completed.identity;

        if !identity.email_verified {
            tracing::warn!(subject = %identity.subject, "google email not verified");
        }

        let user = repo::upsert_google_user(
            &self.pool,
            &identity.subject,
            &identity.email,
            identity.email_verified,
            identity.name.as_deref(),
            identity.picture.as_deref(),
        )
        .await?;

        // Session: opaque 256-bit token; only the hash is stored (ADR-0002).
        let session_token = crate::platform::crypto::generate_token("");
        let token_hash = crate::platform::crypto::hash_token(&session_token);
        repo::create_session(
            &self.pool,
            user.id,
            &token_hash,
            user_agent,
            self.session_ttl,
        )
        .await?;

        crate::modules::audit::record(
            &self.pool,
            Some(user.id),
            "user.signed_in",
            Some("user"),
            Some(user.id),
            serde_json::json!({ "provider": "google" }),
        )
        .await;

        // Honor the validated internal `next` target captured at flow start.
        let redirect_to = match stored.redirect_to.as_deref() {
            Some(next) => self.browser_base_url.join(next).unwrap_or_else(|_| {
                self.browser_base_url
                    .join("/dashboard")
                    .expect("static path")
            }),
            None => self
                .browser_base_url
                .join("/dashboard")
                .expect("static path"),
        };

        Ok(LoginOutcome {
            session_token,
            redirect_to,
        })
    }

    /// Resolves the current user from a raw session token (None when invalid/expired).
    pub async fn current_user(&self, session_token: &str) -> Result<Option<User>, IdentityError> {
        let token_hash = crate::platform::crypto::hash_token(session_token);
        repo::resolve_session_user(&self.pool, &token_hash).await
    }

    /// Fetches a user profile by id (only reachable through a live session).
    pub async fn current_user_by_id(&self, user_id: Uuid) -> Result<Option<User>, IdentityError> {
        let user = db::query_as::<User>(
            "SELECT id, email, display_name, avatar_url, created_at FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(user)
    }

    pub async fn logout(&self, session_token: &str, user_id: Uuid) -> Result<(), IdentityError> {
        let token_hash = crate::platform::crypto::hash_token(session_token);
        repo::revoke_session(&self.pool, &token_hash).await?;
        crate::modules::audit::record(
            &self.pool,
            Some(user_id),
            "user.signed_out",
            Some("user"),
            Some(user_id),
            serde_json::json!({}),
        )
        .await;
        Ok(())
    }

    pub async fn revoke_all_sessions(&self, user_id: Uuid) -> Result<u64, IdentityError> {
        repo::revoke_all_sessions(&self.pool, user_id).await
    }

    /// Issues a single-use CLI login code for an already signed-in user, bound
    /// to the TUI's PKCE challenge. Returns the raw code (only its hash is stored).
    pub async fn issue_cli_code(
        &self,
        user_id: Uuid,
        code_challenge: &str,
    ) -> Result<String, IdentityError> {
        let code = crate::platform::crypto::generate_token("");
        let code_hash = crate::platform::crypto::hash_token(&code);
        repo::save_cli_code(
            &self.pool,
            &code_hash,
            user_id,
            code_challenge,
            CLI_CODE_TTL,
        )
        .await?;
        crate::modules::audit::record(
            &self.pool,
            Some(user_id),
            "cli.login_approved",
            Some("user"),
            Some(user_id),
            serde_json::json!({}),
        )
        .await;
        Ok(code)
    }

    /// Exchanges a CLI login code + PKCE verifier for a session token. The
    /// session is an ordinary `browser_sessions` row, so logout, expiry and
    /// "sign out everywhere" apply to it unchanged.
    pub async fn exchange_cli_code(
        &self,
        code: &str,
        code_verifier: &str,
        user_agent: Option<&str>,
    ) -> Result<CliLogin, IdentityError> {
        if !is_pkce_verifier(code_verifier) {
            return Err(IdentityError::InvalidFlow);
        }
        let code_hash = crate::platform::crypto::hash_token(code);
        let (user_id, challenge) = repo::take_cli_code(&self.pool, &code_hash)
            .await?
            .ok_or(IdentityError::InvalidFlow)?;
        if pkce_s256(code_verifier) != challenge {
            tracing::warn!("cli login pkce mismatch");
            return Err(IdentityError::InvalidFlow);
        }

        let session_token = crate::platform::crypto::generate_token("");
        let token_hash = crate::platform::crypto::hash_token(&session_token);
        repo::create_session(
            &self.pool,
            user_id,
            &token_hash,
            user_agent,
            self.session_ttl,
        )
        .await?;

        crate::modules::audit::record(
            &self.pool,
            Some(user_id),
            "user.signed_in",
            Some("user"),
            Some(user_id),
            serde_json::json!({ "provider": "cli" }),
        )
        .await;

        Ok(CliLogin {
            session_token,
            expires_at: time::OffsetDateTime::now_utc() + self.session_ttl,
        })
    }

    pub fn failure_redirect(&self, code: &str) -> url::Url {
        let mut url = self.browser_base_url.join("/login").expect("static path");
        url.set_query(Some(&format!("error={code}")));
        url
    }
}

/// Lifetime of a CLI login code between browser approval and TUI exchange.
pub const CLI_CODE_TTL: std::time::Duration = std::time::Duration::from_secs(120);

/// Result of a CLI code exchange.
pub struct CliLogin {
    /// Raw session token; the TUI sends it as `Authorization: Bearer`.
    pub session_token: String,
    pub expires_at: time::OffsetDateTime,
}

/// RFC 7636 S256 challenge: base64url (no padding) of SHA-256(verifier).
pub fn pkce_s256(verifier: &str) -> String {
    use base64::Engine;
    use sha2::Digest;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(sha2::Sha256::digest(verifier.as_bytes()))
}

/// RFC 7636 verifier: 43..=128 chars of `[A-Za-z0-9-._~]`.
pub fn is_pkce_verifier(s: &str) -> bool {
    (43..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

/// An S256 challenge is always exactly 43 base64url chars.
pub fn is_pkce_challenge(s: &str) -> bool {
    s.len() == 43
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn sha256_hex(input: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(input.as_bytes()))
}
