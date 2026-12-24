use super::{Error, Result, model::*};
use crate::collector;
use crate::config::{Field, Secret, Security, StartupResult};
use reqwest::{Certificate, Client, Identity, redirect::Policy, tls::TlsInfo};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

#[derive(Clone, Default)]
pub struct Probe(Option<(Client, Arc<Semaphore>)>);
pub struct Proof {
    pub durable_at: i64,
    pub sampled: i64,
}

impl Probe {
    pub fn configured(security: &Security) -> StartupResult<Self> {
        match Secret::ProbePem.read()? {
            Some(pem) => Self::with_identity(security, &pem),
            None if security.probe_ca.is_some() => Err(Secret::ProbePem.invalid()),
            None => Ok(Self::default()),
        }
    }

    pub(crate) fn with_identity(security: &Security, pem: &str) -> StartupResult<Self> {
        let path = security
            .probe_ca
            .as_ref()
            .ok_or_else(|| Field::ProbeCa.invalid())?;
        let ca = std::fs::read(path).map_err(|_| Field::ProbeCa.invalid())?;
        Self::new(&ca, pem.as_bytes())
    }

    pub fn new(ca: &[u8], pem: &[u8]) -> StartupResult<Self> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        // Reqwest defers parsing its rustls trust anchors until build(). Check
        // them separately so a bad CA is not attributed to the client key.
        let mut roots = RootCertStore::empty();
        for der in CertificateDer::pem_slice_iter(ca) {
            roots
                .add(der.map_err(|_| Field::ProbeCa.invalid())?)
                .map_err(|_| Field::ProbeCa.invalid())?;
        }
        if roots.is_empty() {
            return Err(Field::ProbeCa.invalid());
        }
        let cert = Certificate::from_pem(ca).map_err(|_| Field::ProbeCa.invalid())?;
        let id = Identity::from_pem(pem).map_err(|_| Secret::ProbePem.invalid())?;
        let client = Client::builder()
            .tls_certs_only([cert])
            .identity(id)
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(3))
            .pool_max_idle_per_host(0)
            .tls_info(true)
            .build()
            .map_err(|_| Secret::ProbePem.invalid())?;
        Ok(Self(Some((client, Arc::new(Semaphore::new(8))))))
    }
    pub async fn check(&self, node: &Node, now: i64) -> Result<Proof> {
        let (_, slots) = self.0.as_ref().ok_or(Error::Unavailable)?;
        let _permit = slots.try_acquire().map_err(|_| Error::Unavailable)?;
        let body = self.fetch(node).await?;
        collector::proof(&body, node, now)
    }
    pub(crate) async fn fetch(&self, node: &Node) -> Result<Vec<u8>> {
        let (client, _) = self.0.as_ref().ok_or(Error::Unavailable)?;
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
        Ok(body)
    }
}
