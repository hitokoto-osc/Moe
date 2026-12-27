mod debounce;
pub mod model;
pub mod rollup;
mod view;
use crate::{
    config::{Settings, StartupResult},
    registry::{Error, Registry, Result, now},
    storage::{self, Reader},
    tsdb::{self, Gateway},
};
use model::*;
use rollup::Batch;
use std::io::Read;
use tokio::time::{self, Duration, MissedTickBehavior};
use tokio_util::sync::CancellationToken;
pub(crate) use view::{Gap as LedgerGap, Grain, Point, Reason as GapReason};
pub use view::{Publisher, Query, Response, View};

#[derive(strum::EnumString)]
pub enum LedgerTask {
    #[strum(serialize = "--freeze")]
    Freeze,
    #[strum(serialize = "--inspect-ledger")]
    Inspect,
    #[strum(serialize = "--correct")]
    Correct,
    #[strum(serialize = "--reconcile")]
    Reconcile,
    #[strum(serialize = "--verify-recovery")]
    Verify,
}
fn input<T: serde::de::DeserializeOwned>() -> Result<T> {
    let mut data = String::new();
    std::io::stdin()
        .take(1024 * 1024 + 1)
        .read_to_string(&mut data)
        .map_err(|_| Error::Invalid)?;
    if data.len() > 1024 * 1024 {
        return Err(Error::Invalid);
    }
    decode(&data)
}
async fn receipt(cfg: &tsdb::Settings) -> Result<Confirmation> {
    let path = cfg.receipt.as_ref().ok_or(Error::Unavailable)?;
    if tokio::fs::metadata(path)
        .await
        .map_err(|_| Error::Unavailable)?
        .len()
        > 16384
    {
        return Err(Error::Invalid);
    }
    decode(
        &tokio::fs::read_to_string(path)
            .await
            .map_err(|_| Error::Unavailable)?,
    )
}
async fn work(db: &Reader, head: &State, t: i64) -> Result<(Vec<rollup::Input>, i64)> {
    let from = head.sealed_before;
    let end = t / HOUR * HOUR;
    if from > end {
        return Err(Error::Conflict);
    }
    let until = end.min(from + 7 * 24 * HOUR);
    let mut inputs = db.inputs(from, until).await?;
    if until < end {
        inputs.extend(db.inputs(until.max(end - 48 * HOUR), end).await?);
    }
    Ok((inputs, until))
}

pub async fn operate(task: LedgerTask, s: Settings) -> StartupResult<String> {
    let t = now()?;
    if matches!(task, LedgerTask::Inspect | LedgerTask::Verify) {
        let db = storage::inspect(&s.database).await?;
        let state = if matches!(task, LedgerTask::Inspect) {
            db.head().await?.ok_or(Error::Missing)?
        } else {
            db.recovery(&receipt(&s.tsdb).await?, t).await?
        };
        return encode(&state).map_err(Into::into);
    }
    let (db, mut writer) = storage::open(&s.database).await?;
    let state = match task {
        LedgerTask::Freeze => writer.initialize(input()?, t).await?,
        LedgerTask::Correct => {
            writer
                .correct(input()?, &receipt(&s.tsdb).await?, t)
                .await?
        }
        LedgerTask::Reconcile => {
            let head = db.head().await?.ok_or(Error::Missing)?;
            let (inputs, until) = work(&db, &head, t).await?;
            let rows = rollup::compute(&Gateway::new(&s.tsdb)?, inputs).await?;
            let batch = Batch {
                state: head,
                rows,
                until,
                proof: receipt(&s.tsdb).await.ok(),
            };
            writer.commit_batch(batch, t).await?
        }
        LedgerTask::Inspect | LedgerTask::Verify => return Err(Error::Invalid.into()),
    };
    encode(&state).map_err(Into::into)
}

pub async fn run(
    db: Reader,
    registry: Registry,
    cfg: tsdb::Settings,
    view: Publisher,
    cancel: CancellationToken,
) -> std::io::Result<()> {
    let mut tick = time::interval(Duration::from_secs(30));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut last = None;
    loop {
        tokio::select! {_=cancel.cancelled()=>return Ok(()),_=tick.tick()=>{}}
        let Ok(t) = now() else { continue };
        let Ok(Some(head)) = db.head().await else {
            continue;
        };
        let proof = receipt(&cfg).await.ok();
        if let Some(p) = &proof {
            if p.state == head && db.needs_publication(&head).await.unwrap_or(false) {
                let batch = Batch {
                    state: head.clone(),
                    rows: Vec::new(),
                    proof: proof.clone(),
                    until: head.sealed_before,
                };
                if registry.commit(batch).await.is_err() {
                    tracing::warn!("publication refused");
                }
            }
            if let Err(e) = view.refresh(&db, p, t).await {
                tracing::warn!(code = e.code(), "publication unavailable");
            }
        }
        let slot = (t - 600) / HOUR;
        if last == Some(slot) {
            continue;
        }
        let result = async {
            let (inputs, until) = work(&db, &head, t).await?;
            debounce::run(inputs, &registry, &cfg, head, until, &cancel).await
        }
        .await;
        match result {
            Ok(()) => last = Some(slot),
            Err(e) => tracing::warn!(code = e.code(), "hourly reconciliation deferred"),
        }
    }
}
