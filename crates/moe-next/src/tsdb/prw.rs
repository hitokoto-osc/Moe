use super::{Backend, JOB, Metric, Settings, client};
use crate::{
    registry::{Error, Result, model::*},
    storage::Inventory,
};
use axum::{
    body::Bytes,
    http::{HeaderName, header},
};
use prost::Message;
use snap::raw::{Decoder, Encoder, decompress_len};
use std::{collections::BTreeMap, sync::Arc};
use strum::{EnumString, IntoStaticStr};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub const VERSION_HEADER: HeaderName = HeaderName::from_static("x-prometheus-remote-write-version");
pub const VERSION: &str = "0.1.0";
pub const MEDIA: &str = "application/x-protobuf";
pub const ENCODING: &str = "snappy";

pub enum Machine {
    Node { id: NodeId, fp: Fingerprint },
    Push { id: NodeId, fp: Fingerprint },
    Central,
}

#[derive(Message)]
struct Batch {
    #[prost(message, repeated, tag = "1")]
    timeseries: Vec<Series>,
}
#[derive(Message)]
struct Series {
    #[prost(message, repeated, tag = "1")]
    labels: Vec<LabelPair>,
    #[prost(message, repeated, tag = "2")]
    samples: Vec<Sample>,
}
#[derive(Message)]
struct LabelPair {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(string, tag = "2")]
    value: String,
}
#[derive(Message)]
struct Sample {
    #[prost(double, tag = "1")]
    value: f64,
    #[prost(int64, tag = "2")]
    timestamp: i64,
}
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd, EnumString, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum Key {
    #[strum(serialize = "__name__")]
    Name,
    CodeClass,
    Instance,
    Job,
    Le,
    NodeId,
    Route,
    Site,
}
#[derive(EnumString)]
#[strum(serialize_all = "snake_case")]
enum Route {
    Sentence,
    Ping,
    Status,
    Debug,
    Unknown,
}
#[derive(EnumString)]
enum Class {
    #[strum(serialize = "1xx")]
    Info,
    #[strum(serialize = "2xx")]
    Success,
    #[strum(serialize = "3xx")]
    Redirect,
    #[strum(serialize = "4xx")]
    Client,
    #[strum(serialize = "5xx")]
    Server,
}
#[derive(EnumString)]
enum Bucket {
    #[strum(
        serialize = "0.001",
        serialize = "0.003",
        serialize = "0.01",
        serialize = "0.025",
        serialize = "0.05",
        serialize = "0.1",
        serialize = "0.25",
        serialize = "1.0",
        serialize = "1",
        serialize = "+Inf"
    )]
    Known,
}

fn dimensions(labels: &BTreeMap<Key, String>, metric: Metric) -> Result<()> {
    use Key::*;
    let get = |k| labels.get(&k).ok_or(Error::Invalid);
    let allowed: &[Key] = match metric {
        Metric::Site => {
            get(Site)?
                .parse::<crate::collector::Site>()
                .map_err(|_| Error::Invalid)?;
            &[Site]
        }
        Metric::Http => {
            get(CodeClass)?
                .parse::<Class>()
                .map_err(|_| Error::Invalid)?;
            &[Route, CodeClass]
        }
        Metric::Bucket => {
            get(Le)?.parse::<Bucket>().map_err(|_| Error::Invalid)?;
            &[Route, Le]
        }
        Metric::Count | Metric::Sum => &[Route],
        _ => &[],
    };
    if allowed.contains(&Route) {
        get(Route)?
            .parse::<self::Route>()
            .map_err(|_| Error::Invalid)?;
    }
    if labels
        .keys()
        .any(|k| !matches!(k, Name | NodeId | Instance | Job) && !allowed.contains(k))
    {
        return Err(Error::Invalid);
    }
    Ok(())
}
fn rewrite(input: &[u8], machine: &Machine, inventory: &Inventory, now: i64) -> Result<Vec<u8>> {
    if decompress_len(input).map_err(|_| Error::Invalid)? > 2 * 1024 * 1024 {
        return Err(Error::Invalid);
    }
    let raw = Decoder::new()
        .decompress_vec(input)
        .map_err(|_| Error::Invalid)?;
    let mut batch = Batch::decode(raw.as_slice()).map_err(|_| Error::Invalid)?;
    if !(1..=1024).contains(&batch.timeseries.len()) {
        return Err(Error::Invalid);
    }
    let (mut low, mut high, mut count) = (i64::MAX, 0, 0);
    for series in &mut batch.timeseries {
        count += series.samples.len();
        if series.samples.is_empty() || count > 32768 || series.labels.len() > 8 {
            return Err(Error::Invalid);
        }
        let mut labels = BTreeMap::new();
        for pair in series.labels.drain(..) {
            let key = pair.name.parse::<Key>().map_err(|_| Error::Invalid)?;
            if pair.value.len() > 128 || labels.insert(key, pair.value).is_some() {
                return Err(Error::Invalid);
            }
        }
        let metric = labels
            .get(&Key::Name)
            .ok_or(Error::Invalid)?
            .parse::<Metric>()
            .map_err(|_| Error::Invalid)?;
        dimensions(&labels, metric)?;
        let id = match machine {
            Machine::Node { .. } => return Err(Error::Forbidden),
            Machine::Push { id, .. } => {
                if labels.get(&Key::NodeId).is_some_and(|v| v != id.as_str()) {
                    return Err(Error::Forbidden);
                }
                id.clone()
            }
            Machine::Central => {
                NodeId::try_from(labels.get(&Key::NodeId).ok_or(Error::Forbidden)?.clone())?
            }
        };
        let mut previous = 0;
        for sample in &series.samples {
            let ts = sample.timestamp;
            if !((now - 30 * 86400) * 1000..=(now + 30) * 1000).contains(&ts)
                || ts <= previous
                || !sample.value.is_finite()
                || sample.value < 0.0
            {
                return Err(Error::Invalid);
            }
            previous = ts;
            low = low.min(ts);
            high = high.max(ts);
            if high - low > 24 * 3600 * 1000 {
                return Err(Error::Invalid);
            }
            inventory.allow(&id, machine, ts / 1000, now)?;
        }
        labels.insert(Key::NodeId, id.as_str().to_owned());
        labels.insert(Key::Instance, id.as_str().to_owned());
        labels.insert(Key::Job, JOB.to_owned());
        series.labels = labels
            .into_iter()
            .map(|(key, value)| {
                let name: &'static str = key.into();
                LabelPair {
                    name: name.to_owned(),
                    value,
                }
            })
            .collect();
    }
    Encoder::new()
        .compress_vec(&batch.encode_to_vec())
        .map_err(|_| Error::Unavailable)
}

#[derive(Clone)]
pub struct Forwarder {
    client: reqwest::Client,
    url: String,
    slots: Arc<Semaphore>,
}
impl Forwarder {
    pub fn new(config: &Settings) -> Result<Self> {
        let path = match config.backend {
            Backend::VictoriaMetrics => "/api/v1/write",
            Backend::GreptimeDb => "/v1/prometheus/write",
        };
        Ok(Self {
            client: client()?,
            url: config.host.endpoint(config.write_port, path),
            slots: Arc::new(Semaphore::new(8)),
        })
    }
    pub fn reserve(&self) -> Result<OwnedSemaphorePermit> {
        self.slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Unavailable)
    }
    pub async fn send(
        &self,
        machine: Machine,
        inventory: Arc<Inventory>,
        body: Bytes,
        at: i64,
    ) -> Result<()> {
        let bytes = rewrite(&body, &machine, &inventory, at)?;
        let response = self
            .client
            .post(&self.url)
            .header(header::CONTENT_TYPE, MEDIA)
            .header(header::CONTENT_ENCODING, ENCODING)
            .header(VERSION_HEADER, VERSION)
            .header(header::USER_AGENT, env!("CARGO_PKG_NAME"))
            .body(reqwest::Body::wrap_stream(futures_util::stream::unfold(
                Bytes::from(bytes),
                |mut rest| async move {
                    if rest.is_empty() {
                        return None;
                    }
                    let chunk = rest.split_to(rest.len().min(16 * 1024));
                    Some((Ok::<_, std::io::Error>(chunk), rest))
                },
            )))
            .send()
            .await
            .map_err(|_| Error::Unavailable)?;
        if !response.status().is_success() {
            return Err(Error::Unavailable);
        }
        Ok(())
    }
}
