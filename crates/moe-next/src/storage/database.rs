use crate::{
    config::DatabaseUrl,
    registry::{Error, Result},
};
pub(super) use migration::write_options;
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
pub async fn open(url: &DatabaseUrl) -> Result<(Reader, Writer)> {
    if let Some(parent) = url.sqlite_file.as_deref().and_then(std::path::Path::parent)
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|_| Error::Unavailable)?;
    }
    let mut primary = options(url, 1);
    primary.map_sqlx_sqlite_opts(|o| {
        o.create_if_missing(true)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(3))
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
    });
    let writer = Database::connect(primary).await?;
    migration::run(&writer, migration::Direction::Up).await?;
    Ok((inspect(url).await?, Writer(writer)))
}
pub async fn inspect(url: &DatabaseUrl) -> Result<Reader> {
    let mut secondary = options(url, 4);
    secondary.map_sqlx_sqlite_opts(|o| o.read_only(true).busy_timeout(Duration::from_secs(3)));
    let reader = Database::connect(secondary).await?;
    Ok(Reader(reader))
}
