use super::{
    Confirmed,
    evidence::{Anchor, Durable, Sample},
    merge::Peer,
};
use crate::registry::model::{Fingerprint, Instance};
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
        if self.peer.server_id != node.server_id
            || Some(&self.sample.instance_id) != node.instance_id.as_ref()
        {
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

/// The import preview can contain a null lifetime. It can never be archived.
#[derive(Deserialize)]
struct ImportPreview {
    schema_version: u8,
    pending_import: bool,
    sample: ImportSample,
    durable: Durable,
    #[serde(flatten)]
    peer: Peer,
}
#[derive(Deserialize)]
struct ImportSample {
    instance_id: Instance,
    pending_import: bool,
    sampled_at_s: i64,
    generation: i64,
    sample_seq: i64,
    lifetime: Option<super::Counts>,
}
pub(crate) struct Report {
    pub peer: Peer,
    pub instance: Instance,
    pub generation: i64,
    pub seq: i64,
    pub sampled: i64,
    pub lifetime: Option<u64>,
    pub durable: Durable,
    pub anchors: Vec<Anchor>,
    pub hash: Fingerprint,
    pub anchor_hash: Fingerprint,
}
impl Report {
    pub fn decode(bytes: &[u8], now: i64) -> Result<Self, Error> {
        let hash = Fingerprint::hash(bytes);
        if let Ok(s) = serde_json::from_slice::<Snapshot>(bytes) {
            if s.schema_version != 1
                || s.pending_import
                || !s.peer.valid()
                || !s.sample.confirms(s.durable, &s.anchors, now)
            {
                return Err(Error::Invalid);
            }
            let anchor_hash =
                Fingerprint::hash(&serde_json::to_vec(&s.anchors).map_err(|_| Error::Invalid)?);
            return Ok(Self {
                peer: s.peer,
                instance: s.sample.instance_id,
                generation: s.sample.generation,
                seq: s.sample.sample_seq,
                sampled: s.sample.sampled_at_s,
                lifetime: Some(s.sample.lifetime.all),
                durable: s.durable,
                anchors: s.anchors,
                hash,
                anchor_hash,
            });
        }
        let s: ImportPreview = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        let i = s.sample;
        if s.schema_version != 1
            || !s.pending_import
            || !i.pending_import
            || i.lifetime.is_some()
            || !s.peer.valid()
            || i.generation <= 0
            || i.sample_seq <= 0
            || s.durable.generation != i.generation
            || !(now - 90..=now + 5).contains(&i.sampled_at_s)
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            peer: s.peer,
            instance: i.instance_id,
            generation: i.generation,
            seq: i.sample_seq,
            sampled: i.sampled_at_s,
            lifetime: None,
            durable: s.durable,
            anchors: vec![],
            hash,
            anchor_hash: Fingerprint::hash(&[]),
        })
    }
}
