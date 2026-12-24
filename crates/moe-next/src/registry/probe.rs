use super::{Error, Result, model::*};
use reqwest::{Certificate, Client, Identity, redirect::Policy, tls::TlsInfo};
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

#[derive(Clone, Default)]
pub struct Probe(Option<(Client, Arc<Semaphore>)>);
pub struct Proof {
    pub durable_at: i64,
    pub sampled: i64,
}

#[derive(Deserialize)]
struct Snapshot {
    schema_version: u8,
    server_id: NodeId,
    pending_import: bool,
    sample: Sample,
    durable: Durable,
}
#[derive(Deserialize)]
struct Sample {
    instance_id: Instance,
    generation: u64,
    sampled_at_s: i64,
    sample_seq: u64,
    pending_import: bool,
    lifetime: Counts,
}
#[derive(Deserialize)]
struct Counts {
    all: u64,
}
#[derive(Deserialize)]
struct Durable {
    generation: u64,
    through_sample_seq: u64,
    last_second: i64,
}

impl Snapshot {
    fn verify(self, node: &Node, now: i64) -> Result<Proof> {
        let s = self.sample;
        let d = self.durable;
        if self.schema_version != 1
            || self.server_id != node.server_id
            || self.pending_import
            || s.instance_id != node.instance_id
            || s.pending_import
            || s.lifetime.all > i64::MAX as u64
            || s.generation != d.generation
            || d.through_sample_seq == 0
            || d.through_sample_seq > s.sample_seq
            || !(now - 90..=now + 5).contains(&s.sampled_at_s)
            || !(now - 120..=s.sampled_at_s).contains(&d.last_second)
        {
            return Err(Error::Conflict);
        }
        Ok(Proof {
            durable_at: d.last_second,
            sampled: now,
        })
    }
}
impl Probe {
    pub fn new(ca: &[u8], pem: &[u8]) -> Result<Self> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let cert = Certificate::from_pem(ca).map_err(|_| Error::Invalid)?;
        let id = Identity::from_pem(pem).map_err(|_| Error::Invalid)?;
        let client = Client::builder()
            .tls_certs_only([cert])
            .identity(id)
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(3))
            .pool_max_idle_per_host(0)
            .tls_info(true)
            .build()
            .map_err(|_| Error::Invalid)?;
        Ok(Self(Some((client, Arc::new(Semaphore::new(8))))))
    }
    pub async fn check(&self, node: &Node, now: i64) -> Result<Proof> {
        let (client, slots) = self.0.as_ref().ok_or(Error::Unavailable)?;
        let _permit = slots.try_acquire().map_err(|_| Error::Unavailable)?;
        let mut response = client
            .get(format!("https://{}/snapshot", node.snapshot_addr))
            .send()
            .await
            .map_err(|_| Error::Unavailable)?;
        let leaf = response
            .extensions()
            .get::<TlsInfo>()
            .and_then(TlsInfo::peer_certificate)
            .ok_or(Error::Forbidden)?;
        if !node.auth_fp.matches(Fingerprint::hash(leaf).as_str()) {
            return Err(Error::Forbidden);
        }
        if response.status() != 200 {
            return Err(Error::Unavailable);
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
            if body.len() + chunk.len() > 512 * 1024 {
                return Err(Error::Conflict);
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice::<Snapshot>(&body)
            .map_err(|_| Error::Conflict)?
            .verify(node, now)
    }
}
