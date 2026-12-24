use super::{
    Confirmed,
    evidence::{Anchor, Durable, Sample},
    merge::Peer,
};
use crate::registry::{Error, Probe, model::Node, now};
use entity::PollError;
use serde::Deserialize;
use tokio::time::{Duration, timeout};

#[derive(Deserialize)]
struct Snapshot {
    schema_version: u8,
    pending_import: bool,
    sample: Sample,
    durable: Durable,
    anchors: Vec<Anchor>,
    #[serde(flatten)]
    peer: Peer,
}
impl Snapshot {
    fn verify(self, node: &Node, at: i64) -> Result<(Peer, Confirmed), PollError> {
        if self.peer.server_id != node.server_id || self.sample.instance_id != node.instance_id {
            return Err(PollError::Identity);
        }
        if self.schema_version != 1
            || self.pending_import
            || !self.peer.valid()
            || !self.sample.confirms(self.durable, &self.anchors, at)
        {
            return Err(PollError::InvalidSnapshot);
        }
        Ok((
            self.peer,
            Confirmed {
                anchors: self.anchors,
                durable_at: self.durable.last_second,
            },
        ))
    }
}
pub(crate) fn decode(bytes: &[u8], node: &Node, at: i64) -> Result<(Peer, Confirmed), PollError> {
    let snapshot: Snapshot =
        serde_json::from_slice(bytes).map_err(|_| PollError::InvalidSnapshot)?;
    snapshot.verify(node, at)
}

pub(super) async fn poll(probe: &Probe, node: &Node) -> Result<(Peer, Confirmed), PollError> {
    let bytes = timeout(Duration::from_secs(1), probe.fetch(node))
        .await
        .map_err(|_| PollError::Timeout)?
        .map_err(|e| match e {
            Error::Forbidden => PollError::Identity,
            Error::Conflict => PollError::InvalidSnapshot,
            _ => PollError::Transport,
        })?;
    decode(&bytes, node, now().map_err(|_| PollError::Transport)?)
}
