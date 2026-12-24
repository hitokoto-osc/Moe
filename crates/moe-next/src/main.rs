#![forbid(unsafe_code)]
use moe_next::{Error, LedgerTask, Probe, config, openapi, operate, public_openapi, run};
use std::{env, process::ExitCode};
#[derive(strum::EnumString)]
enum Task {
    #[strum(serialize = "--print-schema")]
    PrintSchema,
    #[strum(serialize = "--print-openapi")]
    PrintOpenapi,
    #[strum(serialize = "--print-public-openapi")]
    PrintPublicOpenapi,
    #[strum(serialize = "--check-config")]
    CheckConfig,
}

async fn start() -> config::StartupResult<()> {
    let mut args = env::args_os().skip(1);
    let task = args
        .next()
        .map(|v| {
            v.to_str()
                .ok_or(Error::Invalid)?
                .parse::<Task>()
                .map(Ok)
                .or_else(|_| {
                    v.into_string()
                        .map_err(|_| Error::Invalid)?
                        .parse::<LedgerTask>()
                        .map(Err)
                        .map_err(|_| Error::Invalid)
                })
        })
        .transpose()?;
    if args.next().is_some() {
        return Err(Error::Invalid.into());
    }
    match task {
        Some(Ok(Task::PrintSchema)) => {
            println!("{}", config::schema()?);
            return Ok(());
        }
        Some(Ok(Task::PrintOpenapi)) => {
            println!("{}", openapi()?);
            return Ok(());
        }
        Some(Ok(Task::PrintPublicOpenapi)) => {
            println!("{}", public_openapi()?);
            return Ok(());
        }
        Some(Ok(Task::CheckConfig)) => {
            return config::check();
        }
        Some(Err(task)) => {
            println!("{}", operate(task, config::load()?).await?);
            return Ok(());
        }
        None => (),
    }
    let settings = config::load()?;
    let probe = Probe::configured(&settings.security)?;
    run(settings, probe).await
}
#[tokio::main]
async fn main() -> ExitCode {
    match start().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Moe Next: {e}");
            ExitCode::FAILURE
        }
    }
}
