//! PostgreSQL pool creation and embedded migrations.

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

/// Builds a connection pool with bounded resources.
pub async fn create_pool(database_url: &str) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(10)
        .min_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .idle_timeout(std::time::Duration::from_secs(300))
        .connect(database_url)
        .await
}

/// Applies embedded migrations. Idempotent; safe to run on every boot.
pub async fn run_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await.map(|_| ())
}
