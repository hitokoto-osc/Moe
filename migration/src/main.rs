#![forbid(unsafe_code)]
use migration::{Direction, Migrator, MigratorTrait};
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
    let Ok(db) = Database::connect(opts).await else {
        eprintln!("Database connection failed");
        return ExitCode::FAILURE;
    };
    if migration::run(&db, direction).await.is_err() {
        eprintln!("Migration failed");
        return ExitCode::FAILURE;
    }
    let Ok(applied) = Migrator::get_applied_migrations(&db).await else {
        return ExitCode::FAILURE;
    };
    println!("Applied migrations: {}", applied.len());
    ExitCode::SUCCESS
}
