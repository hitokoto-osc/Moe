use crate::registry::{Error, Result};
use tracing_appender::{
    non_blocking::{NonBlockingBuilder, WorkerGuard},
    rolling,
};
use tracing_subscriber::{filter::Targets, layer::SubscriberExt, util::SubscriberInitExt};
pub fn start() -> Result<WorkerGuard> {
    let file = rolling::Builder::new()
        .rotation(rolling::Rotation::DAILY)
        .max_log_files(7)
        .filename_prefix("moe-next.log")
        .build("log")
        .map_err(|_| Error::Unavailable)?;
    let (log, guard) = NonBlockingBuilder::default()
        .buffered_lines_limit(1024)
        .finish(file);
    tracing_subscriber::registry()
        .with(Targets::new().with_target("moe_next", tracing::Level::INFO))
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(log),
        )
        .try_init()
        .map_err(|_| Error::Unavailable)?;
    Ok(guard)
}
