#![forbid(unsafe_code)]
use migration::{DatabaseFailure, Direction, Migrator, MigratorTrait, Stage};
use sea_orm::{ConnectOptions, Database};
use std::{env, process::ExitCode};

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(direction) = args
        .next()
        .and_then(|s| s.to_str()?.parse::<Direction>().ok())
        .filter(|_| args.next().is_none())
    else {
        eprintln!("Usage: migration up|down");
        return ExitCode::FAILURE;
    };
    let Ok(Some(mut url)) = moe_env::read(moe_env::DATABASE) else {
        eprintln!("Moe: set {}", moe_env::DATABASE);
        return ExitCode::FAILURE;
    };
    let mut opts = ConnectOptions::new(std::mem::take(&mut *url));
    opts.sqlx_logging(false)
        .max_connections(1)
        .map_sqlx_sqlite_opts(|o| o.create_if_missing(true).foreign_keys(true));
    match apply(opts, direction).await {
        Ok(count) => {
            println!("Applied migrations: {count}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Database {error}");
            ExitCode::FAILURE
        }
    }
}

async fn apply(opts: ConnectOptions, direction: Direction) -> Result<usize, DatabaseFailure> {
    let db = Database::connect(opts)
        .await
        .map_err(|e| DatabaseFailure::classify(Stage::Connect, e))?;
    migration::run(&db, direction)
        .await
        .map_err(|e| DatabaseFailure::classify(Stage::Migrate, e))?;
    Migrator::get_applied_migrations(&db)
        .await
        .map(|applied| applied.len())
        .map_err(|e| DatabaseFailure::classify(Stage::History, e))
}
