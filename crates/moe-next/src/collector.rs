mod evidence;
mod merge;
mod poller;
pub(crate) use merge::Peer;
pub(crate) use poller::Report;
#[cfg(test)]
mod view_tests;
pub(crate) use evidence::{Anchor, Counts, Durable, Sample, Site};
pub(crate) use merge::{
    Aggregate, All, Down, Hitokoto, Memory, Series, ServerStatus, Statistic, Status,
};

use crate::registry::{
    self, Probe, Registry,
    model::{EndpointMode, Lifecycle, Node},
};
use arc_swap::ArcSwapOption;
use entity::PollError;
use futures_util::{StreamExt, stream};
use merge::Merge;
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::watch,
    time::{self, Duration, Instant, MissedTickBehavior},
};
use tokio_util::sync::CancellationToken;

pub struct Observation {
    pub node: Node,
    pub at: i64,
    pub result: Result<Confirmed, PollError>,
}
pub(crate) const PUSH_TTL: i64 = 30;
pub struct Confirmed {
    pub durable_at: i64,
    pub anchors: Vec<Anchor>,
}
struct Published {
    epoch: u64,
    expires: Instant,
    data: Arc<Statistic>,
}

#[derive(Clone)]
pub struct View {
    slot: Arc<ArcSwapOption<Published>>,
    changes: watch::Receiver<u64>,
}
impl View {
    pub fn read(&self) -> Option<Arc<Statistic>> {
        let data = self.slot.load();
        let data = data.as_ref()?;
        (data.epoch == *self.changes.borrow() && data.expires > Instant::now())
            .then(|| data.data.clone())
    }
}
pub struct Collector {
    registry: Registry,
    probe: Probe,
    view: View,
}
pub fn new(registry: Registry, probe: Probe) -> (Collector, View) {
    let view = View {
        slot: Arc::default(),
        changes: registry.changes(),
    };
    (
        Collector {
            registry,
            probe,
            view: view.clone(),
        },
        view,
    )
}
pub(crate) fn proof(bytes: &[u8], node: &Node, at: i64) -> registry::Result<registry::Proof> {
    let (_, data) = poller::decode(bytes, node, at).map_err(|_| registry::Error::Conflict)?;
    Ok(registry::Proof {
        durable_at: data.durable_at,
        sampled: at,
    })
}
pub fn millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
impl Collector {
    pub async fn run(self, cancel: CancellationToken) -> std::io::Result<()> {
        let mut timer = time::interval(Duration::from_secs(6));
        timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _=cancel.cancelled()=>return Ok(()),
                _=async {timer.tick().await; self.round().await;}=>{}
            }
        }
    }
    async fn round(&self) {
        let epoch = *self.view.changes.borrow();
        let Ok(nodes) = self.registry.list().await else {
            tracing::warn!("collector registry read failed");
            return;
        };
        let active = nodes
            .into_iter()
            .filter(|n| matches!(n.state, Lifecycle::Active | Lifecycle::Draining));
        let mut results: Vec<_> = stream::iter(active)
            .map(|node| self.collect(node))
            .buffer_unordered(32)
            .filter_map(std::future::ready)
            .collect()
            .await;
        results.sort_unstable_by(|a, b| a.0.node_id.as_str().cmp(b.0.node_id.as_str()));
        if results.is_empty() {
            self.view.slot.store(None);
            return;
        }
        let mut merge = Merge::default();
        let mut ttl = 1800;
        for (node, result) in results {
            if node.endpoint == EndpointMode::EdgePush && result.is_ok() {
                let age = registry::now()
                    .unwrap_or(i64::MAX)
                    .saturating_sub(node.last_report_at.unwrap_or(0));
                ttl = ttl.min((PUSH_TTL - age).clamp(0, PUSH_TTL) as u64);
            }
            match result {
                Ok(peer) => merge.online(peer),
                Err(since) => merge.down(node.name, since),
            }
        }
        self.view.slot.store(Some(Arc::new(Published {
            epoch,
            expires: Instant::now() + Duration::from_secs(ttl),
            data: Arc::new(merge.finish(millis())),
        })));
    }
    async fn collect(&self, node: Node) -> Option<(Node, Result<merge::Peer, i64>)> {
        if node.endpoint == EndpointMode::EdgePush {
            let at = registry::now().ok()?;
            let result = self.registry.pushed(&node, at);
            if node.offline && node.last_error != Some(PollError::Timeout) {
                let obs = Observation {
                    node: node.clone(),
                    at,
                    result: Err(PollError::Timeout),
                };
                if let Err(e) = self.registry.observe(obs).await {
                    tracing::warn!(
                        node = node.node_id.as_str(),
                        code = e.code(),
                        "push timeout not recorded"
                    );
                }
            }
            return node.public.then_some((node, result));
        }
        let (mut peer, result) = match poller::poll(&self.probe, &node).await {
            Ok((peer, confirmed)) => (Some(peer), Ok(confirmed)),
            Err(error) => (None, Err(error)),
        };
        let at = registry::now().ok()?;
        let since = node.down_since.unwrap_or(at);
        let error = result.as_ref().err().copied();
        let obs = Observation {
            node: node.clone(),
            at,
            result,
        };
        if let Err(e) = self.registry.observe(obs).await {
            tracing::warn!(
                node = node.node_id.as_str(),
                code = e.code(),
                "observation rejected"
            );
            peer = None;
        } else if let Some(error) = error
            && Some(error) != node.last_error
        {
            tracing::warn!(node = node.node_id.as_str(), ?error, "snapshot unavailable");
        }
        node.public.then(|| (node, peer.ok_or(since)))
    }
}
