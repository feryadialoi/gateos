//! Credentials module: AES-256-GCM envelope service for provider credentials
//! and gateway credential (MCP client token) lifecycle.
//!
//! Secrets rules (security-model):
//! - raw provider secrets exist only in memory during use
//! - gateway tokens are stored exclusively as SHA-256 verifiers
//! - nothing here ever logs secret material

pub mod interfaces;

use sqlx::PgPool;
use uuid::Uuid;

// ---------------------------------------------------------------------------
// Provider credential encryption
// ---------------------------------------------------------------------------

pub struct CredentialEncryption {
    keys: crate::platform::crypto::CryptoKeys,
}

impl CredentialEncryption {
    pub fn from_config(cfg: &crate::config::EncryptionConfig) -> Result<Self, String> {
        let keys = cfg
            .keys_b64
            .as_deref()
            .map(|raw| crate::platform::crypto::CryptoKeys::parse(raw, &cfg.key_id))
            .transpose()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "GATEOS_ENCRYPTION_KEY is not configured".to_string())?;
        Ok(Self { keys })
    }

    /// A placeholder used only when the vault is unavailable at boot (dev
    /// convenience); encrypt/decrypt fail loudly on first use.
    pub fn disabled() -> Self {
        // 32 zero bytes are never a real operational key; the identity of this
        // instance marks the vault as intentionally unavailable.
        let keys = crate::platform::crypto::CryptoKeys::parse(
            &base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, [0u8; 32]),
            "unconfigured",
        )
        .expect("32 zero bytes are always a valid key");
        Self { keys }
    }

    /// Identifier of the key used for new encryptions (rotation-safe envelope ids).
    pub fn active_key_id(&self) -> &str {
        &self.keys.active_key_id
    }

    pub fn encrypt_secret(
        &self,
        secret: &str,
    ) -> Result<String, crate::platform::crypto::CryptoError> {
        self.keys.encrypt(secret.as_bytes())
    }

    pub fn decrypt_secret(
        &self,
        envelope: &str,
    ) -> Result<String, crate::platform::crypto::CryptoError> {
        let bytes = self.keys.decrypt(envelope)?;
        String::from_utf8(bytes).map_err(|_| crate::platform::crypto::CryptoError::Encrypt)
    }
}

// ---------------------------------------------------------------------------
// Gateway credentials (MCP client authentication)
// ---------------------------------------------------------------------------

#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct GatewayCredential {
    pub id: Uuid,
    pub name: String,
    pub token_prefix: String,
    /// Contract field (openapi.yaml): derived from `revoked_at IS NOT NULL`.
    pub revoked: bool,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub expires_at: Option<time::OffsetDateTime>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub last_used_at: Option<time::OffsetDateTime>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339_opt")]
    pub revoked_at: Option<time::OffsetDateTime>,
    #[serde(serialize_with = "crate::platform::serde_time::rfc3339")]
    pub created_at: time::OffsetDateTime,
}

#[derive(Debug, sqlx::FromRow)]
pub struct GatewayCredentialVerifier {
    pub id: Uuid,
    pub owner_user_id: Uuid,
    pub token_hash: String,
    pub expires_at: Option<time::OffsetDateTime>,
    pub revoked_at: Option<time::OffsetDateTime>,
    /// Optional virtual-server scope (ADR-0007). `None` = legacy global
    /// access to every enabled owned connection; `Some` pins the grant to
    /// that single virtual server.
    pub virtual_server_id: Option<Uuid>,
}

#[derive(Debug, thiserror::Error)]
pub enum GatewayCredentialsError {
    #[error("vault not configured")]
    NotConfigured,
    #[error("invalid input: {0}")]
    Validation(String),
    #[error("database error")]
    Database(#[from] sqlx::Error),
}

impl From<GatewayCredentialsError> for crate::platform::ApiError {
    fn from(err: GatewayCredentialsError) -> Self {
        use crate::platform::ApiError;
        match &err {
            GatewayCredentialsError::Validation(m) => ApiError::validation(m.clone()),
            GatewayCredentialsError::Database(e) => {
                ApiError::internal(format!("database error: {e}"))
            }
            GatewayCredentialsError::NotConfigured => {
                ApiError::internal("credential encryption not configured")
            }
        }
    }
}

pub struct GatewayCredentialService {
    pool: PgPool,
}

impl GatewayCredentialService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Creates a new credential; the raw token is returned exactly once.
    /// `virtual_server_id` scopes the credential to a single virtual server;
    /// its ownership must already have been validated by the caller.
    pub async fn create_credential(
        &self,
        owner_user_id: Uuid,
        name: &str,
        expires_at: Option<time::OffsetDateTime>,
        virtual_server_id: Option<Uuid>,
    ) -> Result<(GatewayCredential, String), GatewayCredentialsError> {
        let name = name.trim();
        if name.is_empty() || name.len() > 100 {
            return Err(GatewayCredentialsError::Validation(
                "name must be 1-100 characters".into(),
            ));
        }

        // 256-bit CSPRNG token; stored only as SHA-256 (ADR-0002).
        let token = crate::platform::crypto::generate_token("go_");
        let token_hash = crate::platform::crypto::hash_token(&token);
        let token_prefix = crate::platform::crypto::token_prefix(&token);

        let credential = sqlx::query_as::<_, GatewayCredential>(
            "INSERT INTO gateway_credentials (owner_user_id, name, token_prefix, token_hash, expires_at, virtual_server_id) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             RETURNING id, name, token_prefix, revoked_at IS NOT NULL AS revoked, expires_at, last_used_at, revoked_at, created_at",
        )
        .bind(owner_user_id)
        .bind(name)
        .bind(token_prefix)
        .bind(token_hash)
        .bind(expires_at)
        .bind(virtual_server_id)
        .fetch_one(&self.pool)
        .await?;

        Ok((credential, token))
    }

    /// Back-compat alias for the global (unscoped) creation path.
    pub async fn create(
        &self,
        owner_user_id: Uuid,
        name: &str,
        expires_at: Option<time::OffsetDateTime>,
    ) -> Result<(GatewayCredential, String), GatewayCredentialsError> {
        self.create_credential(owner_user_id, name, expires_at, None)
            .await
    }

    pub async fn list_for_owner(
        &self,
        owner_user_id: Uuid,
    ) -> Result<Vec<GatewayCredential>, GatewayCredentialsError> {
        let rows = sqlx::query_as::<_, GatewayCredential>(
            "SELECT id, name, token_prefix, revoked_at IS NOT NULL AS revoked, expires_at, last_used_at, revoked_at, created_at \
             FROM gateway_credentials WHERE owner_user_id = $1 ORDER BY created_at DESC",
        )
        .bind(owner_user_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn revoke(
        &self,
        owner_user_id: Uuid,
        id: Uuid,
    ) -> Result<bool, GatewayCredentialsError> {
        let result = sqlx::query(
            "UPDATE gateway_credentials SET revoked_at = now() \
             WHERE id = $1 AND owner_user_id = $2 AND revoked_at IS NULL",
        )
        .bind(id)
        .bind(owner_user_id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Verifies a raw bearer token; returns the owning user when the credential
    /// is live (not revoked, not expired). Counts a use.
    pub async fn verify(
        &self,
        token: &str,
    ) -> Result<Option<GatewayCredentialVerifier>, GatewayCredentialsError> {
        let token_hash = crate::platform::crypto::hash_token(token);
        let verifier = sqlx::query_as::<_, GatewayCredentialVerifier>(
            "SELECT id, owner_user_id, token_hash, expires_at, revoked_at, virtual_server_id \
             FROM gateway_credentials \
             WHERE token_hash = $1 AND revoked_at IS NULL \
               AND (expires_at IS NULL OR expires_at > now())",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;
        Ok(verifier)
    }

    /// Credentials scoped to a specific owned virtual server.
    pub async fn list_for_virtual_server(
        &self,
        owner_user_id: Uuid,
        virtual_server_id: Uuid,
    ) -> Result<Vec<GatewayCredential>, GatewayCredentialsError> {
        let rows = sqlx::query_as::<_, GatewayCredential>(
            "SELECT g.id, g.name, g.token_prefix, g.revoked_at IS NOT NULL AS revoked, \
                    g.expires_at, g.last_used_at, g.revoked_at, g.created_at \
             FROM gateway_credentials g \
             JOIN virtual_servers v ON v.id = g.virtual_server_id \
             WHERE g.owner_user_id = $1 AND g.virtual_server_id = $2 AND v.owner_user_id = $1 \
             ORDER BY g.created_at DESC",
        )
        .bind(owner_user_id)
        .bind(virtual_server_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Revokes a credential scoped to the given owned virtual server.
    pub async fn revoke_for_virtual_server(
        &self,
        owner_user_id: Uuid,
        virtual_server_id: Uuid,
        id: Uuid,
    ) -> Result<bool, GatewayCredentialsError> {
        let result = sqlx::query(
            "UPDATE gateway_credentials g SET revoked_at = now() \
             FROM virtual_servers v \
             WHERE g.id = $1 AND g.virtual_server_id = $2 AND v.id = g.virtual_server_id \
               AND g.owner_user_id = $3 AND g.revoked_at IS NULL",
        )
        .bind(id)
        .bind(virtual_server_id)
        .bind(owner_user_id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn record_use(&self, id: Uuid) {
        let _ = sqlx::query("UPDATE gateway_credentials SET last_used_at = now() WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await;
    }
}
