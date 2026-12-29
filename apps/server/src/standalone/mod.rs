//! Standalone mode (ADR-0012): GateOS for one person, as one program. SQLite
//! instead of PostgreSQL, the web UI inside, and no sign-in.
//!
//! What stands in for the sign-in: the server listens on 127.0.0.1 only, and
//! [`local_only`] refuses what other websites could send there.

mod data;
mod local_only;
mod web;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use axum::Router;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::bootstrap;
use crate::config::{Config, EncryptionConfig, Environment, GoogleConfig};
use crate::modules::identity::interfaces::AuthUser;
use crate::platform::db;

pub const DEFAULT_PORT: u16 = 8180;

/// Open streams (MCP clients keep one) get this long to end on Ctrl+C.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

pub struct Options {
    pub port: u16,
    pub data_dir: PathBuf,
}

/// Each message is for the person who started the program.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(
        "port {0} is already in use. If GateOS is running already, open http://127.0.0.1:{0}. Otherwise choose another port with --port."
    )]
    PortInUse(u16),
    #[error("could not listen on 127.0.0.1:{0}: {1}")]
    Listen(u16, std::io::Error),
    #[error("could not use the data folder: {0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error(
        "{} is missing, but {} is there. The saved credentials can only be read with that key: put the file back, or move the whole folder away to start empty.", .key.display(), .database.display()
    )]
    KeyMissing { key: PathBuf, database: PathBuf },
    #[error("{0} does not hold a valid key: {1}")]
    KeyInvalid(PathBuf, String),
    #[error("could not open {0}: {1}")]
    Database(PathBuf, sqlx::Error),
    #[error("could not prepare {0}: {1}")]
    Migrate(PathBuf, sqlx::migrate::MigrateError),
    #[error("the server stopped: {0}")]
    Serve(std::io::Error),
}

/// A server that is listening, but does not answer before [`Server::run`].
pub struct Server {
    pub state: AppState,
    listener: tokio::net::TcpListener,
}

impl Server {
    /// Takes the port, then opens the data folder, creating what is missing.
    pub async fn start(options: Options) -> Result<Self, Error> {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, options.port))
            .await
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::AddrInUse => Error::PortInUse(options.port),
                _ => Error::Listen(options.port, e),
            })?;
        let port = listener
            .local_addr()
            .map_err(|e| Error::Listen(options.port, e))?
            .port();
        let state = open(&options.data_dir, port).await?;
        Ok(Self { state, listener })
    }

    /// `http://127.0.0.1:<port>`
    pub fn url(&self) -> &str {
        &self.state.config.public_mcp_base_url
    }

    /// Serves until `stop` completes, then closes the database.
    pub async fn run(self, stop: impl Future<Output = ()> + Send + 'static) -> Result<(), Error> {
        let app = bootstrap::build_router(self.state.clone());
        let (stopping, stopped) = tokio::sync::oneshot::channel();
        let server = axum::serve(
            self.listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            stop.await;
            let _ = stopping.send(());
        });
        let grace = async {
            // The sender lives as long as the server does.
            let _ = stopped.await;
            tokio::time::sleep(SHUTDOWN_GRACE).await;
        };
        let result = tokio::select! {
            result = async { server.await } => result.map_err(Error::Serve),
            () = grace => Ok(()),
        };
        // Bounded: a call that is still running may hold a connection.
        let _ = tokio::time::timeout(SHUTDOWN_GRACE, self.state.pool.close()).await;
        result
    }
}

/// The state of a standalone server: the data folder, opened, and its one user.
pub async fn open(data_dir: &std::path::Path, port: u16) -> Result<AppState, Error> {
    let data = data::prepare(data_dir)?;
    let database = |e| Error::Database(data.database.clone(), e);
    let pool = db::open_sqlite(&data.database).await.map_err(database)?;
    db::run_migrations(&pool)
        .await
        .map_err(|e| Error::Migrate(data.database.clone(), e))?;
    let user = local_user(&pool).await.map_err(database)?;
    let mut state = AppState::build(config(port, &data), pool);
    state.local_user = Some(user);
    Ok(state)
}

fn config(port: u16, data: &data::DataFolder) -> Config {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let base = format!("http://{address}");
    Config {
        environment: Environment::Development,
        database_url: String::new(),
        bind_addr: address.to_string(),
        browser_base_url: url::Url::parse(&base).expect("a loopback address is a valid URL"),
        session_ttl: Duration::from_secs(604_800),
        public_mcp_base_url: base,
        typesafe_base_url: crate::modules::jev::client::DEFAULT_BASE_URL.into(),
        typesafe_model: crate::modules::jev::client::DEFAULT_MODEL.into(),
        // MCP servers on this computer are what the mode is for.
        allow_private_networks: true,
        // `local_only` checks the origin of every request.
        allowed_origins: Vec::new(),
        google: GoogleConfig::default(),
        encryption: EncryptionConfig {
            keys_b64: Some(data.key.clone()),
            key_id: "local".into(),
        },
        log_level: "warn".into(),
        log_format: "text".into(),
    }
}

/// Finds the one user, or creates it on the first start.
async fn local_user(pool: &db::Db) -> Result<AuthUser, sqlx::Error> {
    let (user_id, email): (Uuid, String) = db::query_as(
        "INSERT INTO users (email, display_name) VALUES ('local@gateos.local', 'Local user') \
         ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email RETURNING id, email",
    )
    .fetch_one(pool)
    .await?;
    Ok(AuthUser { user_id, email })
}

/// Adds the web UI, and the request checks in front of everything.
pub fn extend(router: Router<AppState>, state: &AppState) -> Router<AppState> {
    let port = state
        .config
        .browser_base_url
        .port_or_known_default()
        .expect("an http URL has a port");
    router
        .fallback(web::serve)
        .layer(axum::middleware::from_fn(move |request, next| {
            local_only::check(port, request, next)
        }))
}
