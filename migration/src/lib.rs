#![forbid(unsafe_code)]
mod diagnostic;
pub use diagnostic::{DatabaseFailure, Stage};
pub use sea_orm_migration::prelude::*;
mod m20261224_000001_registry;
mod m20261224_000002_heartbeat;
mod m20261224_081718_snapshot_archive;
mod m20261224_093050_ledger_publication;
mod m20261226_000001_ingest;

pub const HEARTBEAT_WINDOW: i64 = 32;

use sea_orm::{
    DatabaseConnection, DbBackend, SqliteTransactionMode, TransactionOptions, TransactionTrait,
};

#[derive(Clone, Copy, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum Direction {
    Up,
    Down,
}

pub fn write_options(backend: DbBackend) -> TransactionOptions {
    TransactionOptions {
        sqlite_transaction_mode: (backend == DbBackend::Sqlite)
            .then_some(SqliteTransactionMode::Immediate),
        ..Default::default()
    }
}

pub async fn run(db: &DatabaseConnection, direction: Direction) -> Result<(), DbErr> {
    // SeaORM wraps PostgreSQL DDL automatically. Wrap SQLite DDL and migration
    // history explicitly, so a failed upgrade is safe to retry.
    if db.get_database_backend() == DbBackend::Sqlite {
        let tx = db
            .begin_with_options(write_options(DbBackend::Sqlite))
            .await?;
        match direction {
            Direction::Up => Migrator::up(&tx, None).await?,
            Direction::Down => Migrator::down(&tx, Some(1)).await?,
        }
        tx.commit().await
    } else {
        match direction {
            Direction::Up => Migrator::up(db, None).await,
            Direction::Down => Migrator::down(db, Some(1)).await,
        }
    }
}

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261224_000001_registry::Migration),
            Box::new(m20261224_000002_heartbeat::Migration),
            Box::new(m20261224_081718_snapshot_archive::Migration),
            Box::new(m20261224_093050_ledger_publication::Migration),
            Box::new(m20261226_000001_ingest::Migration),
        ]
    }
}
