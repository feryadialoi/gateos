//! Shared helpers for integration tests against real PostgreSQL.

use std::sync::Arc;

use gateos_server::app_state::AppState;
use gateos_server::config::{Config, EncryptionConfig, GoogleConfig};
use gateos_server::modules::connections::application::ConnectionsService;
use gateos_server::modules::connections::domain::ConnectionInput;
use gateos_server::modules::connections::infrastructure::mcp_client::UpstreamManager;
use gateos_server::modules::credentials::CredentialEncryption;
use gateos_server::platform::db::{self, Db};
use gateos_server::platform::ssrf::SsrfPolicy;

/// The database of the tests: `GATEOS_TEST_DATABASE_URL` (PostgreSQL) when it is set.
/// Otherwise SQLite when it is built in (`--features standalone`); without it the tests skip.
pub fn test_database_url() -> Option<String> {
    std::env::var("GATEOS_TEST_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| cfg!(feature = "standalone").then(|| SQLITE.to_string()))
}

const SQLITE: &str = "sqlite";

/// PostgreSQL by URL, or a new SQLite file for [`SQLITE`].
async fn open(database_url: &str) -> Db {
    #[cfg(feature = "standalone")]
    if database_url == SQLITE {
        let name = format!("gateos-test-{}.db", uuid::Uuid::new_v4());
        return db::open_sqlite(&std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name))
            .await
            .expect("open the SQLite test database");
    }
    db::create_pool(database_url)
        .await
        .expect("connect to test database")
}

/// Builds a fully wired AppState against the test database.
pub async fn app_state(database_url: &str) -> AppState {
    let pool = open(database_url).await;
    db::run_migrations(&pool).await.expect("migrations");

    let env_encryption = EncryptionConfig {
        keys_b64: Some(base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            [7u8; 32],
        )),
        key_id: "test-key".into(),
    };
    let encryption =
        Arc::new(CredentialEncryption::from_config(&env_encryption).expect("test encryption keys"));

    // Tests exercise local stub upstreams, so private networks are allowed.
    let policy = SsrfPolicy {
        allow_private_networks: true,
    };
    let metrics = Arc::new(gateos_server::platform::Metrics::new());
    let upstream = Arc::new(UpstreamManager::new(policy, metrics.clone()));

    let identity = Arc::new(
        gateos_server::modules::identity::application::IdentityService::new(
            pool.clone(),
            // Never used in tests without Google creds: flows fail cleanly.
            Arc::new(
                gateos_server::modules::identity::infrastructure::oidc::LazyOidc::new(
                    gateos_server::modules::identity::infrastructure::oidc::OidcSettings {
                        issuer: "http://127.0.0.1:1".into(),
                        client_id: None,
                        client_secret: None,
                        redirect_url: "http://127.0.0.1:1/".into(),
                    },
                ),
            ),
            std::time::Duration::from_secs(3600),
            url::Url::parse("http://localhost:3000").unwrap(),
        ),
    );

    let gateway_credentials =
        Arc::new(gateos_server::modules::credentials::GatewayCredentialService::new(pool.clone()));
    let jev = Arc::new(gateos_server::modules::jev::JevProvider::new(
        gateos_server::modules::jev::client::DEFAULT_BASE_URL,
        gateos_server::modules::jev::client::DEFAULT_MODEL,
    ));
    let connections = Arc::new(ConnectionsService::new(
        pool.clone(),
        upstream,
        policy,
        encryption,
        url::Url::parse("http://localhost:3000").unwrap(),
        jev.clone(),
    ));

    AppState {
        config: Arc::new(Config {
            environment: gateos_server::config::Environment::Development,
            database_url: database_url.to_string(),
            bind_addr: "127.0.0.1:0".into(),
            browser_base_url: url::Url::parse("http://localhost:3000").unwrap(),
            session_ttl: std::time::Duration::from_secs(3600),
            public_mcp_base_url: "http://127.0.0.1:8080".into(),
            typesafe_base_url: gateos_server::modules::jev::client::DEFAULT_BASE_URL.into(),
            typesafe_model: gateos_server::modules::jev::client::DEFAULT_MODEL.into(),
            allow_private_networks: true,
            allowed_origins: vec!["http://localhost:3000".to_string()],
            google: GoogleConfig::default(),
            encryption: env_encryption.clone(),
            log_level: "warn".into(),
            log_format: "text".into(),
        }),
        pool,
        metrics,
        identity,
        gateway_credentials,
        connections,
        jev,
        core: Arc::new(gateos_server::modules::gateway::GatewayCore::new()),
        auth_limiter: Arc::new(gateos_server::platform::ratelimit::RateLimiter::per_minute(
            1000,
        )),
        #[cfg(feature = "standalone")]
        local_user: None,
    }
}

/// Creates a user row directly (test provisioning; not the OIDC path).
pub async fn provision_user(pool: &Db, email: &str) -> uuid::Uuid {
    let id: uuid::Uuid = db::query_scalar(
        "INSERT INTO users (email, display_name) VALUES ($1, $2) \
         ON CONFLICT (email) DO UPDATE SET display_name = EXCLUDED.display_name \
         RETURNING id",
    )
    .bind(email)
    .bind(email.split('@').next().unwrap_or(email))
    .fetch_one(pool)
    .await
    .expect("provision user");
    id
}

pub fn connection_input(
    display_name: &str,
    server_url: &str,
    auth_type: &str,
    credential: Option<&str>,
) -> ConnectionInput {
    ConnectionInput {
        display_name: display_name.to_string(),
        description: None,
        server_url: server_url.to_string(),
        auth_type: auth_type.to_string(),
        credential: credential.map(ToString::to_string),
    }
}

/// Unique suffix to keep test data isolated between runs.
pub fn unique() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .subsec_nanos();
    format!("t{nanos:x}")
}
