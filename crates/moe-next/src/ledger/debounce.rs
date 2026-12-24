//! Coalesce by primary key while the reader is busy. Partial flushes only
//! replace open hours. The final message alone can ask the writer to seal.
use super::{
    model::*,
    receipt,
    rollup::{self, Batch, Hour, Input},
};
#[cfg(test)]
#[path = "debounce_tests.rs"]
mod tests;
use crate::{
    registry::{Error, Registry, Result, now},
    tsdb::{Gateway, Settings},
};
use futures_util::{StreamExt, stream};
use std::collections::BTreeMap;
use tokio::time::{Duration, Instant, sleep_until};
use tokio_util::sync::CancellationToken;

const LIMIT: usize = 500;
#[derive(Default)]
struct Pending {
    rows: BTreeMap<(String, crate::collector::Site, i64), Hour>,
    first: Option<Instant>,
    last: Option<Instant>,
}
impl Pending {
    fn insert(&mut self, row: Hour, at: Instant) {
        self.first.get_or_insert(at);
        self.last = Some(at);
        self.rows
            .insert((row.node.as_str().to_owned(), row.site, row.hour), row);
    }
    fn deadline(&self) -> Option<Instant> {
        Some((self.first? + Duration::from_secs(60)).min(self.last? + Duration::from_secs(5)))
    }
    async fn flush(&mut self, registry: &Registry, head: &State) -> Result<()> {
        if self.rows.is_empty() {
            return Ok(());
        }
        let pending = std::mem::take(self);
        registry
            .commit(Batch {
                state: head.clone(),
                rows: pending.rows.into_values().collect(),
                proof: None,
                until: head.sealed_before,
            })
            .await?;
        Ok(())
    }
}

pub(super) async fn run(
    inputs: Vec<Input>,
    registry: &Registry,
    cfg: &Settings,
    head: State,
    until: i64,
    cancel: &CancellationToken,
) -> Result<()> {
    let gateway = Gateway::new(cfg)?;
    let mut stream = stream::iter(inputs)
        .map(|input| rollup::compute(&gateway, vec![input]))
        .buffer_unordered(2);
    let mut pending = Pending::default();
    let mut done = false;
    while !done || !pending.rows.is_empty() {
        let deadline = pending.deadline();
        tokio::select! {
            _=cancel.cancelled()=>return pending.flush(registry,&head).await,
            _=sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some()=>pending.flush(registry,&head).await?,
            next=stream.next(),if !done=>match next {
                None=>done=true,
                Some(Err(e))=>{pending.flush(registry,&head).await?;return Err(e);}
                Some(Ok(rows))=>for row in rows{
                    pending.insert(row,Instant::now());
                    if pending.rows.len()>=LIMIT{pending.flush(registry,&head).await?;}
                }
            }
        }
    }
    if now()? < until {
        return Err(Error::Conflict);
    }
    registry
        .commit(Batch {
            state: head,
            rows: Vec::new(),
            proof: receipt(cfg).await.ok(),
            until,
        })
        .await?;
    Ok(())
}
