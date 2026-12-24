use super::{Reader, book::*, database::Writer};
use crate::{
    collector::Site,
    ledger::{
        model::*,
        rollup::{Batch, Hour, Input},
    },
    registry::{Error, Result},
};
use entity::hourly_rollups as hours;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction as Tx, EntityTrait, IntoActiveModel,
    QueryFilter,
};
use std::collections::BTreeMap;
use strum::IntoEnumIterator;

pub(super) type Expected = BTreeMap<(String, i64), i64>;
pub(super) async fn work(tx: &Tx, from: i64, to: i64) -> Result<Expected> {
    let mut expected = Expected::new();
    for (n, end) in intervals(tx, from, to).await? {
        let mut t = from
            .max(n.valid_from)
            .max(n.active_at.ok_or(Error::Conflict)?);
        let end = end.min(n.drained_at.unwrap_or(to));
        while t < end {
            let hour = t / HOUR * HOUR;
            let until = end.min(hour + HOUR);
            let v = expected
                .entry((n.node_id.as_str().to_owned(), hour))
                .or_default();
            *v += until - t;
            if *v > HOUR {
                return Err(Error::Conflict);
            }
            t = until;
        }
    }
    Ok(expected)
}
impl Reader {
    pub async fn inputs(&self, from: i64, to: i64) -> Result<Vec<Input>> {
        let tx = self.snapshot().await?;
        let mut expected = work(&tx, from, to).await?;
        let mut result = Vec::new();
        for (n, _) in intervals(&tx, from, to).await? {
            let key = n.node_id.as_str();
            let mut hours = BTreeMap::new();
            for hour in (from..to).step_by(HOUR as usize) {
                if let Some(seconds) = expected.remove(&(key.to_owned(), hour)) {
                    hours.insert(hour, seconds);
                }
            }
            if hours.is_empty() {
                continue;
            }
            let anchors = anchors(&tx, &n, from, to).await?;
            result.push(Input {
                id: n.node_id,
                hours,
                anchors,
            });
        }
        tx.commit().await?;
        Ok(result)
    }
}
async fn persist(tx: &Tx, rows: Vec<Hour>, now: i64) -> Result<()> {
    use hours::Column as C;
    let Some(min) = rows.iter().map(|r| r.hour).min() else {
        return Ok(());
    };
    let max = rows.iter().map(|r| r.hour).max().ok_or(Error::Conflict)?;
    let mut previous: BTreeMap<_, _> = hours::Entity::find()
        .filter(C::HourUtc.between(min, max))
        .all(tx)
        .await?
        .into_iter()
        .map(|r| ((r.node_id.clone(), r.site.clone(), r.hour_utc), r))
        .collect();
    let mut added = Vec::new();
    for row in rows {
        let node_id = row.node.as_str().to_owned();
        let site = Scope::Site(row.site).key().to_owned();
        let prior = previous.remove(&(node_id.clone(), site.clone(), row.hour));
        let mut next = hours::Model {
            node_id,
            site,
            hour_utc: row.hour,
            delta: row.delta,
            expected_s: row.expected,
            observed_s: row.observed,
            resets: row.resets,
            estimated: i64::from(!row.complete),
            finalizable: i64::from(row.complete),
            updated_at: now,
            revision: 1,
        };
        if let Some(old) = prior {
            next.revision = old.revision;
            next.updated_at = old.updated_at;
            if next == old {
                continue;
            }
            next.updated_at = now;
            next.revision = old.revision.checked_add(1).ok_or(Error::Conflict)?;
            next.into_active_model().reset_all().update(tx).await?;
        } else {
            added.push(next.into_active_model().reset_all());
        }
    }
    for chunk in added.chunks(64) {
        hours::Entity::insert_many(chunk.to_vec())
            .exec_without_returning(tx)
            .await?;
    }
    Ok(())
}
async fn seal(tx: &Tx, current: &State, until: i64, now: i64) -> Result<State> {
    let from = current.sealed_before;
    if until <= from {
        return Ok(current.clone());
    }
    let expected = work(tx, from, until).await?;
    use hours::Column as C;
    let mut details = BTreeMap::new();
    for r in hours::Entity::find()
        .filter(C::HourUtc.gte(from))
        .filter(C::HourUtc.lt(until))
        .all(tx)
        .await?
    {
        let site = r.site.parse::<Site>().map_err(|_| Error::Conflict)?;
        details.insert((r.hour_utc, r.node_id.clone(), site), r);
    }
    let mut next = current.clone();
    'hours: for h in (from..until).step_by(HOUR as usize) {
        let mut totals = next.totals.clone();
        let mut found = false;
        for ((node, hour), &seconds) in &expected {
            if *hour != h {
                continue;
            }
            found = true;
            for site in Site::iter() {
                let Some(row) = details.get(&(h, node.clone(), site)) else {
                    break 'hours;
                };
                if row.expected_s != seconds
                    || row.observed_s != seconds
                    || row.finalizable != 1
                    || row.resets != 0
                    || row.estimated != 0
                    || row.delta < 0
                    || row.revision <= 0
                {
                    break 'hours;
                }
                totals.add(site, row.delta)?;
            }
        }
        if !found {
            break;
        }
        next.totals = totals;
        next.sealed_before = h + HOUR;
    }
    if next.sealed_before > from {
        next.generation = current.generation.checked_add(1).ok_or(Error::Conflict)?;
        advance(tx, current, &next, now).await?;
    }
    Ok(next)
}
impl Writer {
    pub async fn commit_batch(&mut self, batch: Batch, now: i64) -> Result<State> {
        let tx = begin(self).await?;
        let current = state(&tx, true).await?.ok_or(Error::Conflict)?;
        if current != batch.state
            || batch
                .rows
                .iter()
                .any(|r| r.hour < current.sealed_before || r.hour + HOUR > now)
        {
            return Err(Error::Conflict);
        }
        persist(&tx, batch.rows, now).await?;
        let mut result = current.clone();
        if let Some(proof) = batch.proof
            && proof.state == current
        {
            publish(&tx, &current, &proof, now).await?;
            let until = batch.until.min(proof.drained_through).min(now - 48 * HOUR) / HOUR * HOUR;
            result = seal(&tx, &current, until, now).await?;
        }
        tx.commit().await?;
        Ok(result)
    }
}
