use super::model::*;
#[cfg(test)]
#[path = "rollup_tests.rs"]
mod tests;
use crate::{
    collector::{Anchor, Site},
    registry::{Error, Result, model::NodeId},
    tsdb::{Series, TsdbReader, Window},
};
use std::collections::BTreeMap;
use strum::IntoEnumIterator;

pub struct Input {
    pub id: NodeId,
    pub hours: BTreeMap<i64, i64>,
    pub anchors: BTreeMap<i64, Anchor>,
}
#[derive(Clone)]
pub struct Hour {
    pub node: NodeId,
    pub site: Site,
    pub hour: i64,
    pub delta: i64,
    pub expected: i64,
    pub observed: i64,
    pub resets: i64,
    pub complete: bool,
}
pub struct Batch {
    pub state: State,
    pub rows: Vec<Hour>,
    pub proof: Option<Confirmation>,
    pub until: i64,
}
const MAX_GAP_MS: i64 = 30_000;
fn increments(
    samples: &BTreeMap<i64, i64>,
    start: i64,
    end: i64,
    bounds: Option<(i64, i64)>,
) -> Result<(i64, i64, i64)> {
    let mut previous = bounds.map(|b| b.0);
    let mut last = start;
    let (mut delta, mut covered, mut resets) = (0i64, 0, 0);
    for (&ts, &value) in samples.range(start + 1..end) {
        if ts - last <= MAX_GAP_MS {
            covered += ts - last;
        }
        if let Some(p) = previous {
            let n = if value < p {
                resets += 1;
                value
            } else {
                value - p
            };
            delta = delta.checked_add(n).ok_or(Error::Conflict)?;
        }
        previous = Some(value);
        last = ts;
    }
    if last != start && end - last <= MAX_GAP_MS {
        covered += end - last;
    }
    if let (Some((_, finish)), Some(p)) = (bounds, previous) {
        if finish < p {
            resets += 1;
        } else {
            delta = delta.checked_add(finish - p).ok_or(Error::Conflict)?;
        }
    }
    Ok((delta, covered / 1000, resets))
}

fn calculate(input: &Input, data: &Series, h: i64, expected: i64) -> Result<Vec<Hour>> {
    let start = h * 1000;
    let end = (h + HOUR) * 1000;
    let pair = input.anchors.get(&h).zip(input.anchors.get(&(h + HOUR)));
    let aligned = pair.filter(|(a, b)| {
        let (x, y) = (&a.sample, &b.sample);
        x.generation == y.generation
            && x.sample_seq < y.sample_seq
            && (a.durable == b.durable
                || (a.durable.sequence < b.durable.sequence
                    && a.durable.through_sample_seq < y.sample_seq
                    && a.durable.last_second < y.sampled_at_s))
            && x.process.sites.keys().eq(y.process.sites.keys())
    });
    let mut start_value = None;
    let mut restarts = 0;
    for (_, &ts) in data.starts.range(start + 1..end) {
        if start_value.replace(ts).is_some_and(|old| old != ts) {
            restarts += 1;
        }
    }
    let (_, coverage, _) = increments(&data.starts, start, end, None)?;
    let mut rows = Vec::new();
    for site in Site::iter() {
        let mut enabled = true;
        let bounds = if let Some((a, b)) = aligned {
            let (x, y) = (&a.sample, &b.sample);
            enabled = x.process.sites.contains_key(&site);
            let p = |c: &crate::collector::Counts| {
                i64::try_from(c.sites.get(&site).copied().unwrap_or_default())
                    .map_err(|_| Error::Conflict)
            };
            let l = p(&x.process)?;
            let r = p(&y.process)?;
            (r >= l && r - l == p(&y.lifetime)? - p(&x.lifetime)?).then_some((l, r))
        } else {
            None
        };
        let empty = BTreeMap::new();
        let samples = data.sites.get(&site).unwrap_or(&empty);
        let (delta, observed, resets) = increments(samples, start, end, bounds)?;
        let observed = if !enabled && samples.range(start + 1..end).next().is_none() {
            coverage
        } else {
            observed.min(coverage)
        };
        let complete = expected == HOUR
            && observed == expected
            && restarts == 0
            && resets == 0
            && start_value.is_some_and(|t| t > 0 && t <= h)
            && bounds.is_some_and(|(l, r)| delta == r - l);
        rows.push(Hour {
            node: input.id.clone(),
            site,
            hour: h,
            delta,
            observed: observed.min(expected),
            expected,
            resets: resets.max(restarts),
            complete,
        });
    }
    Ok(rows)
}

pub async fn compute(reader: &impl TsdbReader, inputs: Vec<Input>) -> Result<Vec<Hour>> {
    let mut rows = Vec::new();
    for input in inputs {
        let mut partition = None;
        for (&h, &expected) in &input.hours {
            if partition.as_ref().is_none_or(|(until, _)| h >= *until) {
                let to =
                    (h + 6 * HOUR).min(input.hours.last_key_value().map_or(h, |(t, _)| *t) + HOUR);
                let series = reader
                    .samples(Window {
                        id: &input.id,
                        from: h,
                        to,
                    })
                    .await?;
                partition = Some((to, series));
            }
            let (_, series) = partition.as_ref().ok_or(Error::Unavailable)?;
            rows.extend(calculate(&input, series, h, expected)?);
        }
    }
    Ok(rows)
}
