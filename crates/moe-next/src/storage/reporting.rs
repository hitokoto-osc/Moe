use super::{
    Reader,
    book::{latest, state},
};
use crate::collector::Site;
use crate::{
    ledger::model::*,
    registry::{Error, Result},
};
use entity::hourly_rollups as hours;
use futures_util::TryStreamExt;
use sea_orm::QueryOrder;
use std::collections::BTreeMap;
use strum::IntoEnumIterator;

#[derive(Default)]
pub struct Summary {
    pub delta: i64,
    pub observed: i64,
    pub expected: i64,
    pub complete: bool,
}
pub struct Trend {
    pub grouped: BTreeMap<i64, Summary>,
    pub estimated: i64,
}
struct NodeHour {
    hour: i64,
    id: String,
    data: Summary,
    sites: usize,
}
impl NodeHour {
    fn include(&mut self, row: hours::Model) -> Result<()> {
        if row.delta < 0
            || !(0..=HOUR).contains(&row.expected_s)
            || !(0..=row.expected_s).contains(&row.observed_s)
            || row.hour_utc % HOUR != 0
            || row.site.parse::<Site>().is_err()
        {
            return Err(Error::Unavailable);
        }
        self.sites += 1;
        self.data.observed = self.data.observed.min(row.observed_s);
        self.data.expected = self.data.expected.max(row.expected_s);
        self.data.delta = self
            .data
            .delta
            .checked_add(row.delta)
            .ok_or(Error::Unavailable)?;
        self.data.complete &= row.finalizable == 1
            && row.observed_s == row.expected_s
            && row.estimated == 0
            && row.resets == 0;
        Ok(())
    }
    fn finish(self, trend: &mut Trend, since: i64, count: usize) -> Result<()> {
        let data = self.data;
        let valid = data.complete && self.sites == count;
        let sum = trend.grouped.entry(self.hour).or_insert_with(|| Summary {
            complete: true,
            ..Default::default()
        });
        sum.complete &= valid;
        sum.expected += data.expected;
        sum.observed += data.observed;
        sum.delta = sum
            .delta
            .checked_add(data.delta)
            .ok_or(Error::Unavailable)?;
        if valid && self.hour >= since {
            trend.estimated = trend
                .estimated
                .checked_add(data.delta)
                .ok_or(Error::Unavailable)?;
        }
        Ok(())
    }
}
use sea_orm::{
    AccessMode, ColumnTrait, DatabaseTransaction as Tx, DbBackend, EntityTrait, IsolationLevel,
    QueryFilter, TransactionTrait,
};

impl Reader {
    pub(super) async fn snapshot(&self) -> Result<Tx> {
        if self.0.get_database_backend() == DbBackend::Postgres {
            Ok(self
                .0
                .begin_with_config(
                    Some(IsolationLevel::RepeatableRead),
                    Some(AccessMode::ReadOnly),
                )
                .await?)
        } else {
            Ok(self.0.begin().await?)
        }
    }
    pub async fn needs_publication(&self, head: &State) -> Result<bool> {
        let tx = self.snapshot().await?;
        let needs = latest(&tx).await?.is_none_or(|p| p.state != *head);
        tx.commit().await?;
        Ok(needs)
    }
    pub async fn recovery(&self, proof: &Confirmation, now: i64) -> Result<State> {
        let tx = self.snapshot().await?;
        let local = state(&tx, false).await?.ok_or(Error::Missing)?;
        local.dominates(&proof.state)?;
        if let Some(saved) = latest(&tx).await? {
            proof.state.dominates(&saved.state)?;
            if proof.state != saved.state && proof.state != local {
                return Err(Error::Conflict);
            }
        } else if proof.state != local {
            return Err(Error::Conflict);
        }
        if proof.confirmed_at > now
            || proof.confirmed_at < proof.state.sealed_before
            || proof.drained_through < proof.state.sealed_before
            || proof.drained_through > proof.confirmed_at
        {
            return Err(Error::Conflict);
        }
        tx.commit().await?;
        Ok(proof.state.clone())
    }
}
pub trait RollupStore {
    async fn hours(&self, head: &State, scope: Scope, from: i64, to: i64) -> Result<Trend>;
}
impl RollupStore for Reader {
    async fn hours(&self, head: &State, scope: Scope, from: i64, to: i64) -> Result<Trend> {
        use hours::Column as C;
        let tx = self.snapshot().await?;
        let published = latest(&tx).await?.ok_or(Error::Unavailable)?;
        if published.state != *head {
            return Err(Error::Unavailable);
        }
        let mut query = hours::Entity::find().filter(
            sea_orm::Condition::any()
                .add(C::HourUtc.gte(head.sealed_before))
                .add(
                    sea_orm::Condition::all()
                        .add(C::HourUtc.gte(from))
                        .add(C::HourUtc.lt(to)),
                ),
        );
        if scope != Scope::All {
            query = query.filter(C::Site.eq(scope.key()));
        }
        let mut trend = Trend {
            grouped: BTreeMap::new(),
            estimated: head.totals.get(scope)?,
        };
        let count = if scope == Scope::All {
            Site::iter().count()
        } else {
            1
        };
        let mut pending: Option<NodeHour> = None;
        let mut stream = query
            .order_by_asc(C::HourUtc)
            .order_by_asc(C::NodeId)
            .stream(&tx)
            .await?;
        while let Some(row) = stream.try_next().await? {
            if pending
                .as_ref()
                .is_some_and(|g| g.hour != row.hour_utc || g.id != row.node_id)
                && let Some(g) = pending.take()
            {
                g.finish(&mut trend, head.sealed_before, count)?;
            }
            pending
                .get_or_insert_with(|| NodeHour {
                    hour: row.hour_utc,
                    id: row.node_id.clone(),
                    sites: 0,
                    data: Summary {
                        observed: HOUR,
                        complete: true,
                        ..Default::default()
                    },
                })
                .include(row)?;
        }
        drop(stream);
        if let Some(g) = pending {
            g.finish(&mut trend, head.sealed_before, count)?;
        }
        tx.commit().await?;
        Ok(trend)
    }
}
