//! Database access. Every SQL string is written once, for PostgreSQL, and runs
//! on SQLite too when the `standalone` feature is on (ADR-0012).
//!
//! The calls look like sqlx: `db::query_as::<User>("...").bind(id).fetch_optional(pool)`.
//! PostgreSQL gets the SQL unchanged. For SQLite, `now()` becomes a bound value;
//! otherwise the SQL must be what both databases understand.

use sqlx::postgres::{PgConnection, PgPool, PgPoolOptions, PgRow, Postgres};
use time::OffsetDateTime;
use uuid::Uuid;

#[cfg(feature = "standalone")]
use sqlx::sqlite::{Sqlite, SqliteConnection, SqlitePool, SqliteRow};

#[derive(Clone, Debug)]
pub enum Db {
    Postgres(PgPool),
    #[cfg(feature = "standalone")]
    Sqlite(SqlitePool),
}

pub enum Tx {
    Postgres(sqlx::Transaction<'static, Postgres>),
    #[cfg(feature = "standalone")]
    Sqlite(sqlx::Transaction<'static, Sqlite>),
}

impl Db {
    pub async fn begin(&self) -> Result<Tx, sqlx::Error> {
        Ok(match self {
            Self::Postgres(pool) => Tx::Postgres(pool.begin().await?),
            #[cfg(feature = "standalone")]
            Self::Sqlite(pool) => Tx::Sqlite(pool.begin().await?),
        })
    }

    /// Waits until every connection is closed (SQLite then folds its log into the file).
    pub async fn close(&self) {
        match self {
            Self::Postgres(pool) => pool.close().await,
            #[cfg(feature = "standalone")]
            Self::Sqlite(pool) => pool.close().await,
        }
    }
}

impl Tx {
    pub async fn commit(self) -> Result<(), sqlx::Error> {
        match self {
            Self::Postgres(tx) => tx.commit().await,
            #[cfg(feature = "standalone")]
            Self::Sqlite(tx) => tx.commit().await,
        }
    }
}

/// Builds a PostgreSQL connection pool with bounded resources.
pub async fn create_pool(database_url: &str) -> Result<Db, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(10)
        .min_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .idle_timeout(std::time::Duration::from_secs(300))
        .connect(database_url)
        .await
        .map(Db::Postgres)
}

/// Opens the SQLite file, and creates it when it is missing.
#[cfg(feature = "standalone")]
pub async fn open_sqlite(path: &std::path::Path) -> Result<Db, sqlx::Error> {
    use sqlx::sqlite::{
        SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous,
    };
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(std::time::Duration::from_secs(10));
    SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await
        .map(Db::Sqlite)
}

/// Applies embedded migrations. Idempotent; safe to run on every boot.
pub async fn run_migrations(db: &Db) -> Result<(), sqlx::migrate::MigrateError> {
    match db {
        Db::Postgres(pool) => sqlx::migrate!("./migrations").run(pool).await,
        #[cfg(feature = "standalone")]
        Db::Sqlite(pool) => sqlx::migrate!("./migrations-sqlite").run(pool).await,
    }
}

// ---------------------------------------------------------------------------
// Queries
// ---------------------------------------------------------------------------

/// A bound value, of the types the schema uses.
#[derive(Clone, Debug)]
pub enum Arg {
    Uuid(Option<Uuid>),
    Text(Option<String>),
    Bool(bool),
    Int(i64),
    Time(Option<OffsetDateTime>),
    Json(serde_json::Value),
}

macro_rules! arg_from {
    ($($from:ty => |$v:ident| $arg:expr;)*) => {
        $(impl From<$from> for Arg {
            fn from($v: $from) -> Self {
                $arg
            }
        })*
    };
}

arg_from! {
    Uuid => |v| Self::Uuid(Some(v));
    Option<Uuid> => |v| Self::Uuid(v);
    &str => |v| Self::Text(Some(v.to_string()));
    &String => |v| Self::Text(Some(v.clone()));
    String => |v| Self::Text(Some(v));
    Option<&str> => |v| Self::Text(v.map(str::to_string));
    Option<String> => |v| Self::Text(v);
    bool => |v| Self::Bool(v);
    i64 => |v| Self::Int(v);
    OffsetDateTime => |v| Self::Time(Some(v));
    Option<OffsetDateTime> => |v| Self::Time(v);
    serde_json::Value => |v| Self::Json(v);
}

/// Where a query runs: on the pool, or inside a transaction.
pub enum Target<'c> {
    Postgres(&'c PgPool),
    PostgresTx(&'c mut PgConnection),
    #[cfg(feature = "standalone")]
    Sqlite(&'c SqlitePool),
    #[cfg(feature = "standalone")]
    SqliteTx(&'c mut SqliteConnection),
}

impl<'c> From<&'c Db> for Target<'c> {
    fn from(db: &'c Db) -> Self {
        match db {
            Db::Postgres(pool) => Self::Postgres(pool),
            #[cfg(feature = "standalone")]
            Db::Sqlite(pool) => Self::Sqlite(pool),
        }
    }
}

impl<'c> From<&'c mut Tx> for Target<'c> {
    fn from(tx: &'c mut Tx) -> Self {
        match tx {
            Tx::Postgres(tx) => Self::PostgresTx(tx),
            #[cfg(feature = "standalone")]
            Tx::Sqlite(tx) => Self::SqliteTx(tx),
        }
    }
}

/// A row type both databases can produce. `#[derive(sqlx::FromRow)]` is enough.
#[cfg(not(feature = "standalone"))]
pub trait DbRow: for<'r> sqlx::FromRow<'r, PgRow> + Send + Unpin {}
#[cfg(not(feature = "standalone"))]
impl<T> DbRow for T where T: for<'r> sqlx::FromRow<'r, PgRow> + Send + Unpin {}

#[cfg(feature = "standalone")]
pub trait DbRow:
    for<'r> sqlx::FromRow<'r, PgRow> + for<'r> sqlx::FromRow<'r, SqliteRow> + Send + Unpin
{
}
#[cfg(feature = "standalone")]
impl<T> DbRow for T where
    T: for<'r> sqlx::FromRow<'r, PgRow> + for<'r> sqlx::FromRow<'r, SqliteRow> + Send + Unpin
{
}

pub fn query(sql: &'static str) -> Query {
    Query {
        sql,
        args: Vec::new(),
    }
}

pub fn query_as<T: DbRow>(sql: &'static str) -> QueryAs<T> {
    QueryAs {
        query: query(sql),
        row: std::marker::PhantomData,
    }
}

/// The first column of each row.
pub fn query_scalar<T>(sql: &'static str) -> QueryScalar<T>
where
    (T,): DbRow,
{
    QueryScalar(query_as(sql))
}

pub struct Query {
    sql: &'static str,
    args: Vec<Arg>,
}

pub struct QueryAs<T> {
    query: Query,
    row: std::marker::PhantomData<fn() -> T>,
}

pub struct QueryScalar<T>(QueryAs<(T,)>);

pub struct Done {
    rows_affected: u64,
}

impl Done {
    pub fn rows_affected(&self) -> u64 {
        self.rows_affected
    }
}

/// Binds every argument in order. A macro, because `sqlx::query` and
/// `sqlx::query_as` are separate types for each database.
macro_rules! bind_all {
    ($query:expr, $args:expr, $time:expr) => {{
        let mut query = $query;
        for arg in $args {
            query = match arg {
                Arg::Uuid(v) => query.bind(v),
                Arg::Text(v) => query.bind(v),
                Arg::Bool(v) => query.bind(v),
                Arg::Int(v) => query.bind(v),
                Arg::Time(v) => query.bind(v.map($time)),
                Arg::Json(v) => query.bind(v),
            };
        }
        query
    }};
}

/// Runs a query on whichever database the target is: `sqlx::$make::<Database, $row>`
/// from the SQL, then `$method`, then `$out` made from its `$result`.
macro_rules! run {
    ($query:expr, $target:expr, $make:ident $(<$row:ty>)?, $method:ident, $result:ident => $out:expr) => {{
        let Query { sql, args } = $query;
        match $target.into() {
            Target::Postgres(pool) => {
                let query = sqlx::$make::<Postgres $(, $row)?>(sql);
                let $result = bind_all!(query, args, std::convert::identity).$method(pool).await?;
                $out
            }
            Target::PostgresTx(conn) => {
                let query = sqlx::$make::<Postgres $(, $row)?>(sql);
                let $result = bind_all!(query, args, std::convert::identity).$method(conn).await?;
                $out
            }
            #[cfg(feature = "standalone")]
            Target::Sqlite(pool) => {
                let (sql, args) = sqlite::translate(sql, args);
                let query = sqlx::$make::<Sqlite $(, $row)?>(&sql);
                let $result = bind_all!(query, args, sqlite::timestamp).$method(pool).await?;
                $out
            }
            #[cfg(feature = "standalone")]
            Target::SqliteTx(conn) => {
                let (sql, args) = sqlite::translate(sql, args);
                let query = sqlx::$make::<Sqlite $(, $row)?>(&sql);
                let $result = bind_all!(query, args, sqlite::timestamp).$method(conn).await?;
                $out
            }
        }
    }};
}

impl Query {
    pub fn bind(mut self, value: impl Into<Arg>) -> Self {
        self.args.push(value.into());
        self
    }

    pub async fn execute<'c>(self, target: impl Into<Target<'c>>) -> Result<Done, sqlx::Error> {
        Ok(run!(self, target, query, execute, result => Done {
            rows_affected: result.rows_affected(),
        }))
    }
}

impl<T: DbRow> QueryAs<T> {
    pub fn bind(mut self, value: impl Into<Arg>) -> Self {
        self.query = self.query.bind(value);
        self
    }

    pub async fn fetch_one<'c>(self, target: impl Into<Target<'c>>) -> Result<T, sqlx::Error> {
        Ok(run!(self.query, target, query_as<T>, fetch_one, row => row))
    }

    pub async fn fetch_optional<'c>(
        self,
        target: impl Into<Target<'c>>,
    ) -> Result<Option<T>, sqlx::Error> {
        Ok(run!(self.query, target, query_as<T>, fetch_optional, row => row))
    }

    pub async fn fetch_all<'c>(self, target: impl Into<Target<'c>>) -> Result<Vec<T>, sqlx::Error> {
        Ok(run!(self.query, target, query_as<T>, fetch_all, rows => rows))
    }
}

impl<T> QueryScalar<T>
where
    (T,): DbRow,
{
    pub fn bind(self, value: impl Into<Arg>) -> Self {
        Self(self.0.bind(value))
    }

    pub async fn fetch_one<'c>(self, target: impl Into<Target<'c>>) -> Result<T, sqlx::Error> {
        self.0.fetch_one(target).await.map(|(value,)| value)
    }

    pub async fn fetch_optional<'c>(
        self,
        target: impl Into<Target<'c>>,
    ) -> Result<Option<T>, sqlx::Error> {
        let row = self.0.fetch_optional(target).await?;
        Ok(row.map(|(value,)| value))
    }
}

#[cfg(feature = "standalone")]
mod sqlite {
    use std::borrow::Cow;

    use time::format_description::BorrowedFormatItem;
    use time::macros::format_description;
    use time::{OffsetDateTime, UtcOffset};

    use super::Arg;

    /// SQLite compares and sorts times as text, so every one has the same width.
    /// The column defaults in `migrations-sqlite/` write the same form.
    const TIMESTAMP: &[BorrowedFormatItem<'_>] =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:6]Z");

    pub fn timestamp(t: OffsetDateTime) -> String {
        t.to_offset(UtcOffset::UTC)
            .format(TIMESTAMP)
            .expect("a UTC time always has these parts")
    }

    /// SQLite has no `now()`: it becomes one more bound value, the same for the whole statement.
    pub fn translate(sql: &'static str, mut args: Vec<Arg>) -> (Cow<'static, str>, Vec<Arg>) {
        if !sql.contains("now()") {
            return (sql.into(), args);
        }
        args.push(Arg::Time(Some(OffsetDateTime::now_utc())));
        (
            sql.replace("now()", &format!("${}", args.len())).into(),
            args,
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use time::macros::datetime;

        #[test]
        fn times_sort_as_text() {
            let times = [
                datetime!(2026-12-29 09:00:00 UTC),
                datetime!(2026-12-29 09:00:00.12 UTC),
                datetime!(2026-12-29 09:00:00.120001 UTC),
                datetime!(2026-12-29 17:00:01 +8),
            ];
            let text = times.map(timestamp);
            assert!(text.is_sorted(), "{text:?}");
            assert_eq!(text[3], "2026-12-29T09:00:01.000000Z");
        }

        #[test]
        fn now_is_bound_once_after_the_other_values() {
            let (sql, args) = translate(
                "UPDATE t SET a = now(), b = now() WHERE id = $1",
                vec![Arg::Int(7)],
            );
            assert_eq!(sql, "UPDATE t SET a = $2, b = $2 WHERE id = $1");
            assert_eq!(args.len(), 2);
        }
    }
}
