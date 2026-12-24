#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
use super::evidence::Site;
use crate::registry::model::{Label, NodeId};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
struct Memory {
    total: f64,
    free: f64,
    usage: f64,
}
#[derive(Deserialize, Serialize, Clone, Default)]
struct Hitokoto {
    category: Option<Vec<String>>,
    total: u64,
    last_updated: i64,
}
#[derive(Deserialize, Serialize)]
struct ServerStatus {
    memory: Memory,
    load: [f64; 3],
    hitokoto: Hitokoto,
}
#[derive(Serialize, Default)]
struct Status {
    load: [f64; 3],
    memory: f64,
    hitokoto: Hitokoto,
    child_status: Option<Vec<ServerStatus>>,
}

// Wide accumulators preserve exact sums across u64 peers.
#[derive(Default, Deserialize, Serialize)]
struct Series<T = u128> {
    total: T,
    past_minute: T,
    past_hour: T,
    past_day: T,
    day_map: [T; 24],
}
impl Series {
    fn add(&mut self, other: Series<u64>) {
        self.total += u128::from(other.total);
        self.past_minute += u128::from(other.past_minute);
        self.past_hour += u128::from(other.past_hour);
        self.past_day += u128::from(other.past_day);
        for (x, y) in self.day_map.iter_mut().zip(other.day_map) {
            *x += u128::from(y);
        }
    }
}
#[derive(Default, Deserialize, Serialize)]
struct All<T = u128> {
    #[serde(flatten)]
    series: Series<T>,
    five_minutes_map: [T; 5],
}
#[derive(Deserialize)]
struct Requests {
    all: All<u64>,
    hosts: Hosts,
}

// Host keys are operator-configured. Only declared public sites may leave the collector.
#[derive(Deserialize)]
#[serde(from = "BTreeMap<String,Series<u64>>")]
struct Hosts(BTreeMap<Site, Series<u64>>);
impl From<BTreeMap<String, Series<u64>>> for Hosts {
    fn from(input: BTreeMap<String, Series<u64>>) -> Self {
        Self(
            input
                .into_iter()
                .filter_map(|(name, series)| {
                    let site = name.parse::<Site>().ok()?;
                    (site != Site::Other).then_some((site, series))
                })
                .collect(),
        )
    }
}
#[derive(Deserialize)]
pub(super) struct Peer {
    pub server_id: NodeId,
    version: Version,
    server_status: ServerStatus,
    requests: Requests,
}
impl Peer {
    pub fn valid(&self) -> bool {
        let status = &self.server_status;
        status.hitokoto.category.is_some()
            && status
                .load
                .iter()
                .chain([&status.memory.usage])
                .all(|x| (0.0..=u64::MAX as f64).contains(x))
    }
}
#[derive(Default, Serialize)]
struct Aggregate {
    all: All,
    hosts: Option<BTreeMap<Site, Series>>,
}
#[derive(Serialize)]
struct Down {
    id: Label,
    start_timestamp: i64,
}
#[derive(Default, Serialize)]
pub struct Statistic {
    version: String,
    children: Option<Vec<NodeId>>,
    down_server: Vec<Down>,
    status: Status,
    requests: Aggregate,
    pub(super) last_updated: i64,
}
#[derive(Default)]
pub(super) struct Merge {
    data: Statistic,
    version: Option<Version>,
}
impl Merge {
    pub fn online(&mut self, peer: Peer) {
        let data = &mut self.data;
        if self
            .version
            .as_ref()
            .is_none_or(|v| peer.version.cmp_precedence(v).is_gt())
        {
            self.version = Some(peer.version);
        }
        data.children.get_or_insert_default().push(peer.server_id);
        let s = peer.server_status;
        data.status.memory += s.memory.usage;
        for (x, y) in data.status.load.iter_mut().zip(s.load) {
            *x += y;
        }
        if data.status.child_status.is_none()
            || s.hitokoto.last_updated > data.status.hitokoto.last_updated
        {
            data.status.hitokoto = s.hitokoto.clone();
        }
        data.status.child_status.get_or_insert_default().push(s);

        let all = &mut data.requests.all;
        all.series.add(peer.requests.all.series);
        for (x, y) in all
            .five_minutes_map
            .iter_mut()
            .zip(peer.requests.all.five_minutes_map)
        {
            *x += u128::from(y);
        }
        let hosts = data.requests.hosts.get_or_insert_default();
        for (site, series) in peer.requests.hosts.0 {
            hosts.entry(site).or_default().add(series);
        }
    }
    pub fn down(&mut self, id: Label, since: i64) {
        self.data.down_server.push(Down {
            id,
            start_timestamp: since.saturating_mul(1000),
        });
    }
    pub fn finish(mut self, now_ms: i64) -> Statistic {
        self.data.version = self.version.map(|v| v.to_string()).unwrap_or_default();
        self.data.last_updated = now_ms;
        self.data
    }
}
