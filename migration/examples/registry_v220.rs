//! Test fixture. Apply exactly the four unchanged v2.2.0 migrations to a
//! disposable database. Never derive the old schema by downgrading a new one.
#![forbid(unsafe_code)]
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectOptions, Database};
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let Ok(url) = std::env::var("MOE_TEST_DATABASE") else {
        return ExitCode::FAILURE;
    };
    let mut options = ConnectOptions::new(url);
    options
        .sqlx_logging(false)
        .max_connections(1)
        .map_sqlx_sqlite_opts(|o| o.create_if_missing(true));
    let Ok(db) = Database::connect(options).await else {
        return ExitCode::FAILURE;
    };
    if Migrator::up(&db, Some(4)).await.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
