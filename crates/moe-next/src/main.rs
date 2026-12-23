#![forbid(unsafe_code)]
use moe_next::{Error, Probe, config, run};
use std::{env, process::ExitCode};

async fn start() -> Result<(), Error> {
    match env::args().nth(1).as_deref() {
        Some("--print-schema") => {
            println!("{}", config::schema()?);
            return Ok(());
        }
        Some("--check-config") => {
            config::load()?;
            return Ok(());
        }
        Some(_) => return Err(Error::Invalid),
        None => (),
    }
    let settings = config::load()?;
    let probe = match (
        &settings.security.probe_ca,
        env::var("MOE_NEXT_PROBE_PEM").ok(),
    ) {
        (Some(path), Some(pem)) => Probe::new(
            &std::fs::read(path).map_err(|_| Error::Invalid)?,
            pem.as_bytes(),
        )?,
        (None, None) => Probe::default(),
        _ => return Err(Error::Invalid),
    };
    run(settings, probe).await
}
#[tokio::main]
async fn main() -> ExitCode {
    match start().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Moe Next: {}", e.code());
            ExitCode::FAILURE
        }
    }
}
