use super::{Backend, JOB, Metric, Settings, client};
use crate::{
    collector::Site,
    registry::{Error, Result, model::NodeId},
};
use serde::Deserialize;
use std::collections::BTreeMap;

pub struct Window<'a> {
    pub id: &'a NodeId,
    pub from: i64,
    pub to: i64,
}
#[derive(Default)]
pub struct Series {
    pub starts: BTreeMap<i64, i64>,
    pub sites: BTreeMap<Site, BTreeMap<i64, i64>>,
}
pub trait TsdbReader {
    async fn samples(&self, window: Window<'_>) -> Result<Series>;
}
pub struct Gateway {
    client: reqwest::Client,
    backend: Backend,
    endpoint: String,
}
impl Gateway {
    pub fn new(cfg: &Settings) -> Result<Self> {
        Ok(Self {
            client: client()?,
            backend: cfg.backend,
            endpoint: format!("http://127.0.0.1:{}/api/v1/export", cfg.read_port),
        })
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Labels {
    #[serde(rename = "__name__")]
    name: Metric,
    node_id: NodeId,
    instance: NodeId,
    job: String,
    site: Option<Site>,
}
#[derive(Deserialize)]
struct Line {
    metric: Labels,
    timestamps: Vec<i64>,
    values: Vec<f64>,
}
impl TsdbReader for Gateway {
    async fn samples(&self, q: Window<'_>) -> Result<Series> {
        if !matches!(self.backend, Backend::VictoriaMetrics) {
            return Err(Error::Unavailable);
        }
        let site: &'static str = Metric::Site.into();
        let start: &'static str = Metric::Start.into();
        let selector = format!(
            r#"{{__name__=~"{site}|{start}",node_id="{}",job="{JOB}"}}"#,
            q.id.as_str()
        );
        let mut response = self
            .client
            .get(&self.endpoint)
            .query(&[
                ("match[]", selector),
                ("start", q.from.to_string()),
                ("end", q.to.to_string()),
            ])
            .send()
            .await
            .map_err(|_| Error::Unavailable)?;
        if !response.status().is_success() {
            return Err(Error::Unavailable);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
            if body.len() + chunk.len() > 8 * 1024 * 1024 {
                return Err(Error::Unavailable);
            }
            body.extend_from_slice(&chunk);
        }
        let mut data = Series::default();
        for line in serde_json::Deserializer::from_slice(&body).into_iter::<Line>() {
            let line = line.map_err(|_| Error::Unavailable)?;
            let l = line.metric;
            if l.node_id != *q.id
                || l.instance != *q.id
                || l.job != JOB
                || line.values.len() != line.timestamps.len()
            {
                return Err(Error::Conflict);
            }
            let points = match (l.name, l.site) {
                (Metric::Start, None) => &mut data.starts,
                (Metric::Site, Some(s)) => data.sites.entry(s).or_default(),
                _ => return Err(Error::Conflict),
            };
            for (ts, x) in line.timestamps.into_iter().zip(line.values) {
                if !(q.from * 1000..=q.to * 1000).contains(&ts)
                    || !(0.0..=9_007_199_254_740_991.0).contains(&x)
                    || x.fract() != 0.0
                    || points
                        .insert(ts, x as i64)
                        .is_some_and(|old| old != x as i64)
                {
                    return Err(Error::Conflict);
                }
            }
        }
        Ok(data)
    }
}
