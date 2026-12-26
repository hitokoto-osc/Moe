#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
use super::evidence::Site;
use crate::registry::model::{Label, NodeId};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use utoipa::ToSchema;

#[derive(Clone, Deserialize, Serialize, ToSchema)]
pub(crate) struct Memory {
    total: f64,
    free: f64,
    usage: f64,
}
#[derive(Clone, Deserialize, Serialize, Default, ToSchema)]
pub(crate) struct Hitokoto {
    category: Option<Vec<String>>,
    total: u64,
    last_updated: i64,
}
#[derive(Clone, Deserialize, Serialize, ToSchema)]
pub(crate) struct ServerStatus {
    memory: Memory,
    load: [f64; 3],
    hitokoto: Hitokoto,
}
#[derive(Serialize, Default, ToSchema)]
pub(crate) struct Status {
    load: [f64; 3],
    memory: f64,
    hitokoto: Hitokoto,
    child_status: Option<Vec<ServerStatus>>,
}

const WIDE_COUNTER_NOTE: &str = "Non-negative integer counter (wide u128 live sum; JS clients may lose precision above 2^53-1 — use /v2/statistic decimal strings for permanent exact totals)";

fn wide_counter_schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
    utoipa::openapi::schema::ObjectBuilder::new()
        .schema_type(utoipa::openapi::schema::Type::Integer)
        .minimum(Some(0))
        .description(Some(WIDE_COUNTER_NOTE))
        .into()
}

fn wide_counter_array_schema(
    len: usize,
) -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
    utoipa::openapi::schema::ArrayBuilder::new()
        .items(wide_counter_schema())
        .min_items(Some(len))
        .max_items(Some(len))
        .into()
}

fn day_map_schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
    wide_counter_array_schema(24)
}

fn five_minutes_map_schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
    wide_counter_array_schema(5)
}

// Wide accumulators preserve exact sums across u64 peers.
#[derive(Clone, Default, Deserialize, Serialize, ToSchema)]
pub(crate) struct Series<T = u128> {
    #[schema(schema_with = wide_counter_schema)]
    total: T,
    #[schema(schema_with = wide_counter_schema)]
    past_minute: T,
    #[schema(schema_with = wide_counter_schema)]
    past_hour: T,
    #[schema(schema_with = wide_counter_schema)]
    past_day: T,
    #[schema(schema_with = day_map_schema)]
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
#[derive(Clone, Default, Deserialize, Serialize, ToSchema)]
pub(crate) struct All<T = u128> {
    #[serde(flatten)]
    #[schema(value_type = Series)]
    series: Series<T>,
    #[schema(schema_with = five_minutes_map_schema)]
    five_minutes_map: [T; 5],
}
#[derive(Clone, Deserialize)]
struct Requests {
    all: All<u64>,
    hosts: Hosts,
}

// Host keys are operator-configured. Only declared public sites may leave the collector.
#[derive(Clone, Deserialize)]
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
#[derive(Clone, Deserialize)]
pub(crate) struct Peer {
    pub server_id: NodeId,
    pub(crate) version: Version,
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
#[derive(Default, Serialize, ToSchema)]
pub(crate) struct Aggregate {
    #[schema(value_type = All)]
    all: All,
    #[schema(value_type = Option<BTreeMap<String, Series>>)]
    hosts: Option<BTreeMap<Site, Series>>,
}
#[derive(Serialize, ToSchema)]
pub(crate) struct Down {
    id: Label,
    start_timestamp: i64,
}
#[derive(Default, Serialize, ToSchema)]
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
