use super::model::*;
#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
use crate::{
    registry::{Error, Result},
    storage::{Reader, RollupStore},
};
use arc_swap::ArcSwapOption;
use chrono::{DateTime, Datelike, Months, TimeZone};
use chrono_tz::Asia::Shanghai;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
use utoipa::{IntoParams, ToSchema};

use tokio::{
    sync::{Mutex, Semaphore},
    time::{Duration, Instant},
};

#[derive(
    Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Default, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Grain {
    #[default]
    Hour,
    Day,
    Month,
}
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Default, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct Query {
    /// Target site scope (defaults to all)
    #[serde(default)]
    site: Scope,
    /// Inclusive start Unix timestamp in whole UTC hours (must pair with to)
    from: Option<i64>,
    /// Exclusive end Unix timestamp in whole UTC hours (at most 12 calendar months)
    to: Option<i64>,
    /// Aggregation bucket grain (hour, day, or month in Asia/Shanghai; at most 744 points)
    #[serde(default)]
    grain: Grain,
}
#[derive(Serialize, ToSchema)]
pub(crate) struct Point {
    from: i64,
    to: i64,
    delta: Option<String>,
    observed_s: i64,
    expected_s: i64,
    sealed: bool,
}
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = GapReason)]
pub(crate) enum Reason {
    MissingEvidence,
    IncompleteCoverage,
}
#[derive(Serialize, ToSchema)]
#[schema(as = LedgerGap)]
pub(crate) struct Gap {
    from: i64,
    to: i64,
    reason: Reason,
}
#[derive(Serialize, ToSchema)]
#[schema(as = V2StatisticResponse)]
pub struct Response {
    site: Scope,
    generation: i64,
    total: String,
    sealed_before: i64,
    estimated_total: String,
    as_of: i64,
    gaps: Vec<Gap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grain: Option<Grain>,
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<Vec<Point>>,
}

impl Reason {
    fn for_coverage(observed: i64, expected: i64) -> Self {
        if observed < expected {
            Self::IncompleteCoverage
        } else {
            Self::MissingEvidence
        }
    }
}
impl Query {
    fn windows(self) -> Result<Vec<(i64, i64)>> {
        let (mut t, to) = match (self.from, self.to) {
            (None, None) => return Ok(Vec::new()),
            (Some(x), Some(y)) if x >= 0 && x < y && x % HOUR == 0 && y % HOUR == 0 => (x, y),
            _ => return Err(Error::Invalid),
        };
        let dt = DateTime::from_timestamp(t, 0).ok_or(Error::Invalid)?;
        if dt
            .checked_add_months(Months::new(12))
            .is_none_or(|end| end.timestamp() < to)
        {
            return Err(Error::Invalid);
        }
        let mut windows = Vec::new();
        while t < to {
            if windows.len() == 744 {
                return Err(Error::Invalid);
            }
            let day = Shanghai
                .timestamp_opt(t, 0)
                .single()
                .ok_or(Error::Invalid)?
                .date_naive();
            let next = match self.grain {
                Grain::Hour => t + HOUR,
                grain => {
                    let date = if grain == Grain::Day {
                        day.succ_opt()
                    } else {
                        day.with_day(1)
                            .and_then(|x| x.checked_add_months(Months::new(1)))
                    };
                    date.and_then(|d| d.and_hms_opt(0, 0, 0))
                        .and_then(|v| Shanghai.from_local_datetime(&v).single())
                        .ok_or(Error::Invalid)?
                        .timestamp()
                }
            }
            .min(to);
            if next <= t {
                return Err(Error::Invalid);
            }
            windows.push((t, next));
            t = next;
        }
        Ok(windows)
    }
}
async fn render(
    store: &impl RollupStore,
    head: &State,
    q: Query,
    windows: Vec<(i64, i64)>,
    now: i64,
) -> Result<Response> {
    let trend = store
        .hours(head, q.site, q.from.unwrap_or(0), q.to.unwrap_or(0), now)
        .await?;
    let grouped = trend.grouped;
    let estimated = trend.estimated;
    let total = head.totals.get(q.site)?;
    let mut gaps = Vec::new();
    let mut points = Vec::new();
    for (from, to) in windows {
        let mut p = Point {
            from,
            to,
            delta: None,
            observed_s: 0,
            expected_s: 0,
            sealed: to <= head.sealed_before,
        };
        let mut delta = 0i64;
        let mut complete = true;
        for h in (from..to).step_by(HOUR as usize) {
            if let Some(group) = grouped.get(&h) {
                p.observed_s += group.observed;
                p.expected_s += group.expected;
                delta = delta.checked_add(group.delta).ok_or(Error::Unavailable)?;
                complete &= group.complete;
            } else {
                complete = false;
            }
        }
        if complete {
            p.delta = Some(delta.to_string());
        } else {
            gaps.push(Gap {
                from,
                to,
                reason: Reason::for_coverage(p.observed_s, p.expected_s),
            });
        }
        points.push(p);
    }
    if q.from.is_none() {
        for (&t, g) in grouped
            .range(head.sealed_before..)
            .filter(|(_, g)| !g.complete)
            .take(744)
        {
            gaps.push(Gap {
                from: t,
                to: t + HOUR,
                reason: Reason::for_coverage(g.observed, g.expected),
            });
        }
    }
    Ok(Response {
        site: q.site,
        generation: head.generation,
        total: total.to_string(),
        estimated_total: estimated.to_string(),
        sealed_before: head.sealed_before,
        as_of: now,
        gaps,
        grain: q.from.map(|_| q.grain),
        points: q.from.map(|_| points),
    })
}

struct Published {
    head: State,
    cache: Mutex<BTreeMap<Query, (Instant, Arc<Response>)>>,
}
#[derive(Default)]
pub struct Publisher(Arc<ArcSwapOption<Published>>);
impl Publisher {
    pub fn view(&self, store: Reader) -> View {
        View {
            slot: self.0.clone(),
            store,
            limit: Arc::new(Semaphore::new(16)),
        }
    }
    pub async fn refresh(&self, db: &Reader, proof: &Confirmation, t: i64) -> Result<()> {
        let head = db.recovery(proof, t).await?;
        if let Some(previous) = self.0.load_full() {
            head.dominates(&previous.head)?;
            if head == previous.head {
                return Ok(());
            }
        }
        self.0.store(Some(Arc::new(Published {
            head,
            cache: Mutex::default(),
        })));
        Ok(())
    }
}
#[derive(Clone)]
pub struct View {
    slot: Arc<ArcSwapOption<Published>>,
    store: Reader,
    limit: Arc<Semaphore>,
}
impl View {
    pub async fn read(&self, q: Query, now: i64) -> Result<Arc<Response>> {
        let _permit = self.limit.try_acquire().map_err(|_| Error::Busy)?;
        let windows = q.windows()?;
        let current = self.slot.load_full().ok_or(Error::Unavailable)?;
        let mut cache = current.cache.lock().await;
        if let Some((expiry, data)) = cache.get(&q)
            && *expiry > Instant::now()
        {
            return Ok(data.clone());
        }
        let data = Arc::new(render(&self.store, &current.head, q, windows, now).await?);
        cache.retain(|_, (expires, _)| *expires > Instant::now());
        if cache.len() >= 128 {
            cache.pop_first();
        }
        cache.insert(q, (Instant::now() + Duration::from_secs(60), data.clone()));
        Ok(data)
    }
}
