use crate::{
    config::{Listener, Secret, Settings},
    http, logging,
    registry::{self, Error, Probe, Result},
    storage,
};
use tokio::{
    net::TcpListener,
    task::JoinSet,
    time::{Duration, timeout},
};
use tokio_util::sync::CancellationToken;

async fn bind(l: Listener) -> Result<TcpListener> {
    TcpListener::bind((l.host, l.port.get()))
        .await
        .map_err(|_| Error::Unavailable)
}
async fn signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        tokio::select! {s=tokio::signal::ctrl_c()=>s,_=term.recv()=>Ok(())}
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}
pub async fn run(s: Settings, probe: Probe) -> Result<()> {
    let _log = logging::start()?;
    let gateway = http::Gateway::new(
        Secret::GatewayKey.read().ok_or(Error::Invalid)?,
        s.security.origin,
        s.security.central_fingerprint,
    )?;
    let public = bind(s.public).await?;
    let internal = bind(s.internal).await?;
    let (read, write) = storage::open(&s.database).await?;
    let (registry, mut writer) = registry::writer(read, write, s.security.allowed_cidr, probe);
    let cancel = CancellationToken::new();
    let mut tasks = JoinSet::new();
    for (listener, router) in [
        (public, http::public()),
        (internal, http::control(registry, gateway)),
    ] {
        let token = cancel.clone();
        tasks.spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(token.cancelled_owned())
                .await
        });
    }
    tracing::info!("public and internal listeners ready");
    let (mut success, writer_done) = tokio::select! {
        s=signal()=>(s.is_ok(),false),
        _=tasks.join_next()=>(false,false),
        _=&mut writer=>(false,true),
    };
    cancel.cancel();
    let drain = async {
        while let Some(result) = tasks.join_next().await {
            success &= matches!(result, Ok(Ok(())));
        }
    };
    if timeout(Duration::from_secs(10), drain).await.is_err() {
        tasks.shutdown().await;
        success = false;
    }
    if writer_done
        || !matches!(timeout(Duration::from_secs(10), writer).await, Ok(Ok(())))
        || !success
    {
        return Err(Error::Unavailable);
    }
    tracing::info!("shutdown complete");
    Ok(())
}
