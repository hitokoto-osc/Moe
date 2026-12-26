use crate::{
    collector,
    config::{Field, Secret, Settings, StartupResult},
    http, logging,
    registry::{self, Error, Probe},
    storage,
};
use std::{net::IpAddr, num::NonZeroU16};
use tokio::{
    net::TcpListener,
    task::JoinSet,
    time::{Duration, timeout},
};
use tokio_util::sync::CancellationToken;

async fn bind(host: IpAddr, port: NonZeroU16, field: Field) -> StartupResult<TcpListener> {
    TcpListener::bind((host, port.get())).await.map_err(|_| {
        field.problem("could not bind listener, check the local address and port availability")
    })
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
pub async fn run(s: Settings, probe: Probe) -> StartupResult<()> {
    let _log = logging::start(&s.logging)?;
    let gateway = http::Gateway::new(
        Secret::GatewayKey
            .read()?
            .ok_or_else(|| Secret::GatewayKey.invalid())?,
        s.security.origin,
        s.security.central_fingerprint,
    )
    .map_err(|_| Secret::GatewayKey.invalid())?;
    let public = bind(s.public.host, s.public.port, Field::Public).await?;
    let internal = bind(s.internal.host, s.internal.port, Field::Internal).await?;
    let ingest = TcpListener::bind(s.ingest.listen)
        .await
        .map_err(|_| Field::Ingest.invalid())?;
    let (read, write) = storage::open(&s.database).await.map_err(|_| {
        Field::Database
            .problem("could not create the database directory, open or migrate the database, check connectivity and permissions")
    })?;
    let mut allowed = s.security.additional_cidrs;
    allowed.extend(s.security.allowed_cidr);
    let forwarder = crate::tsdb::Forwarder::new(&s.tsdb)?;
    let (registry, mut writer) =
        registry::writer(read.clone(), write, allowed, probe.clone()).await;
    let cancel = CancellationToken::new();
    let mut tasks = JoinSet::new();
    let (collector, view) = collector::new(registry.clone(), probe);
    tasks.spawn(collector.run(cancel.clone()));
    let publisher = crate::ledger::Publisher::default();
    let ledger = publisher.view(read.clone());
    tasks.spawn(crate::ledger::run(
        read,
        registry.clone(),
        s.tsdb,
        publisher,
        cancel.clone(),
    ));
    for (listener, router) in [
        (public, http::public(view, ledger)),
        (
            ingest,
            http::ingest(registry.clone(), forwarder.clone(), s.ingest.origin_key),
        ),
        (
            internal,
            http::control(registry, gateway, forwarder, s.issuer),
        ),
    ] {
        let token = cancel.clone();
        tasks.spawn(async move {
            axum::serve(listener, router)
                .with_graceful_shutdown(token.cancelled_owned())
                .await
        });
    }
    tracing::info!("public, internal and ingest listeners ready");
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
        return Err(Error::Unavailable.into());
    }
    tracing::info!("shutdown complete");
    Ok(())
}
