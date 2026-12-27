use crate::{config::DatabaseUrl, registry::Error};
pub(super) use migration::write_options;
use migration::{DatabaseFailure, Stage};
use sea_orm::{
    ConnectOptions, Database, DatabaseConnection, DbErr, SqlErr,
    sqlx::sqlite::{SqliteJournalMode, SqliteSynchronous},
};
use std::time::Duration;

#[derive(Clone)]
pub struct Reader(pub(super) DatabaseConnection);
pub struct Writer(pub(super) DatabaseConnection);

impl From<DbErr> for Error {
    fn from(e: DbErr) -> Self {
        if matches!(e.sql_err(), Some(SqlErr::UniqueConstraintViolation(_))) {
            Self::Conflict
        } else {
            Self::Unavailable
        }
    }
}
fn options(url: &DatabaseUrl, max: u32) -> ConnectOptions {
    let mut opts = ConnectOptions::new(url.expose());
    opts.max_connections(max)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(4))
        .sqlx_logging(false);
    opts
}
pub async fn open(url: &DatabaseUrl) -> Result<(Reader, Writer), DatabaseFailure> {
    if let Some(parent) = url.sqlite_file.as_deref().and_then(std::path::Path::parent)
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(DatabaseFailure::directory)?;
    }
    let mut primary = options(url, 1);
    primary.map_sqlx_sqlite_opts(|o| {
        o.create_if_missing(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(3))
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
    });
    let writer = Database::connect(primary)
        .await
        .map_err(|e| DatabaseFailure::classify(Stage::Connect, e))?;
    migration::run(&writer, migration::Direction::Up)
        .await
        .map_err(|e| DatabaseFailure::classify(Stage::Migrate, e))?;
    Ok((inspect(url).await?, Writer(writer)))
}
pub async fn inspect(url: &DatabaseUrl) -> Result<Reader, DatabaseFailure> {
    let mut secondary = options(url, 4);
    secondary.map_sqlx_sqlite_opts(|o| o.read_only(true).busy_timeout(Duration::from_secs(3)));
    Database::connect(secondary)
        .await
        .map(Reader)
        .map_err(|e| DatabaseFailure::classify(Stage::ConnectReader, e))
}
