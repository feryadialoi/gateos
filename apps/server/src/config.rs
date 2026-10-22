//! Application configuration loaded from environment (with `.env` support in development).

use std::env;
use std::time::Duration;

use url::Url;

const ENV_PREFIX: &str = "GATEOS_";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Environment {
    Development,
    Production,
}

impl Environment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::Production => "production",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub environment: Environment,
    pub database_url: String,
    pub bind_addr: String,
    pub browser_base_url: Url,
    pub session_ttl: Duration,
    /// Public base URL of the /mcp endpoint (what MCP clients configure).
    pub public_mcp_base_url: String,
    /// TypeSafe System One endpoint used by the builtin jev tools
    /// (builtin://jev connections call this instead of an MCP upstream).
    pub typesafe_base_url: String,
    /// Model alias sent with every builtin jev evaluation.
    pub typesafe_model: String,
    pub allow_private_networks: bool,
    pub allowed_origins: Vec<String>,
    pub google: GoogleConfig,
    pub encryption: EncryptionConfig,
    pub log_level: String,
    pub log_format: String,
}

#[derive(Debug, Clone, Default)]
pub struct GoogleConfig {
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
    pub issuer: String,
}

#[derive(Debug, Clone, Default)]
pub struct EncryptionConfig {
    /// Base64-encoded 32-byte keys, comma separated, first is active for encryption.
    /// Decrypted lazily by the crypto module; raw value never logged.
    pub keys_b64: Option<String>,
    pub key_id: String,
}

impl Config {
    /// Loads configuration from the environment.
    ///
    /// Returns a list of missing/invalid settings rather than failing on the first one.
    pub fn load() -> Result<Self, String> {
        // Load .env from the server directory (dev convenience); failures are non-fatal.
        let _ = dotenvy::from_path(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".env"));

        let environment = match env_var("ENVIRONMENT").as_deref() {
            Some("production") => Environment::Production,
            _ => Environment::Development,
        };

        let mut errors: Vec<String> = Vec::new();

        let database_url = match env_var("DATABASE_URL") {
            Some(v) if !v.is_empty() => v,
            _ => {
                errors.push("GATEOS_DATABASE_URL is required".to_string());
                String::new()
            }
        };

        let bind_addr = env_var("BIND_ADDR").unwrap_or_else(|| "0.0.0.0:8180".to_string());

        let browser_base_url = match env_var("BROWSER_BASE_URL") {
            Some(v) => match Url::parse(&v) {
                Ok(u) => u,
                Err(e) => {
                    errors.push(format!("GATEOS_BROWSER_BASE_URL is not a valid URL: {e}"));
                    Url::parse("http://127.0.0.1:4300").expect("static url")
                }
            },
            None => Url::parse("http://127.0.0.1:4300").expect("static url"),
        };

        let session_ttl = env_var("SESSION_TTL_SECS")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(604_800);

        let public_mcp_base_url =
            env_var("PUBLIC_MCP_BASE_URL").unwrap_or_else(|| "http://127.0.0.1:8180".into());

        let typesafe_base_url = env_var("TYPESAFE_BASE_URL")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| crate::modules::jev::client::DEFAULT_BASE_URL.into());
        let typesafe_model = env_var("TYPESAFE_MODEL")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| crate::modules::jev::client::DEFAULT_MODEL.into());

        let allow_private_networks = env_var("ALLOW_PRIVATE_NETWORKS")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);

        let allowed_origins = env_var("ALLOWED_ORIGINS")
            .map(|v| {
                v.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let google = GoogleConfig {
            client_id: env_var("GOOGLE_CLIENT_ID").filter(|v| !v.is_empty()),
            client_secret: env_var("GOOGLE_CLIENT_SECRET").filter(|v| !v.is_empty()),
            issuer: env_var("GOOGLE_ISSUER")
                .unwrap_or_else(|| "https://accounts.google.com".into()),
        };

        let encryption = EncryptionConfig {
            keys_b64: env_var("ENCRYPTION_KEY").filter(|v| !v.is_empty()),
            key_id: env_var("ENCRYPTION_KEY_ID").unwrap_or_else(|| "k1".into()),
        };

        let log_level = env_var("LOG_LEVEL").unwrap_or_else(|| "info".into());
        let log_format = env_var("LOG_FORMAT").unwrap_or_else(|| "text".into());

        if let Environment::Production = environment {
            if google.client_id.is_none() {
                errors.push("GATEOS_GOOGLE_CLIENT_ID is required in production".to_string());
            }
            if google.client_secret.is_none() {
                errors.push("GATEOS_GOOGLE_CLIENT_SECRET is required in production".to_string());
            }
            if encryption.keys_b64.is_none() {
                errors.push("GATEOS_ENCRYPTION_KEY is required in production".to_string());
            }
        }

        if !errors.is_empty() {
            return Err(errors.join("; "));
        }

        Ok(Self {
            environment,
            database_url,
            bind_addr,
            browser_base_url,
            session_ttl: Duration::from_secs(session_ttl),
            public_mcp_base_url,
            typesafe_base_url,
            typesafe_model,
            allow_private_networks,
            allowed_origins,
            google,
            encryption,
            log_level,
            log_format,
        })
    }

    pub fn is_dev(&self) -> bool {
        self.environment == Environment::Development
    }
}

fn env_var(suffix: &str) -> Option<String> {
    env::var(format!("{ENV_PREFIX}{suffix}")).ok()
}
