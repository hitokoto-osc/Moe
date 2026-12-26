use super::{Error, Result, model::*};
use crate::collector;
use crate::config::{Field, PEM_BEGIN, Secret, Security, StartupResult};
use reqwest::{Certificate, Client, Identity, redirect::Policy, tls::TlsInfo};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, pem::PemObject},
};
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

#[derive(Clone, Default)]
pub struct Probe(Option<(Client, Arc<Semaphore>)>, bool);
pub struct Proof {
    pub durable_at: i64,
    pub sampled: i64,
}

enum Mode {
    Startup,
    Template,
}

impl Probe {
    pub fn allows_fixture(&self) -> bool {
        self.1
    }
    pub fn enabled(&self) -> bool {
        self.0.is_some()
    }
    pub fn configured(security: &Security) -> StartupResult<Self> {
        Self::load(security, Mode::Startup)
    }

    pub(crate) fn check_config(security: &Security) -> StartupResult<()> {
        Self::load(security, Mode::Template).map(drop)
    }

    fn load(security: &Security, mode: Mode) -> StartupResult<Self> {
        // Validate inline roots even when checking a template without a client identity.
        let inline_roots = Secret::ProbeCaPem
            .read()?
            .map(|pem| {
                let blocks = pem.matches(PEM_BEGIN).count();
                Self::roots(pem.as_bytes())
                    .filter(|certs| certs.len() == blocks)
                    .ok_or_else(|| Secret::ProbeCaPem.invalid())
            })
            .transpose()?;
        let Some(pem) = Secret::ProbePem.read()? else {
            if matches!(mode, Mode::Startup)
                && (inline_roots.is_some() || security.probe_ca.is_some())
            {
                return Err(Secret::ProbePem.invalid());
            }
            return Ok(Self::default());
        };
        if let Some(certs) = inline_roots {
            return Self::client(certs, pem.as_bytes());
        }
        let path = security
            .probe_ca
            .as_ref()
            .ok_or_else(|| Field::ProbeCa.invalid())?;
        let ca = std::fs::read(path).map_err(|_| Field::ProbeCa.invalid())?;
        Self::client(
            Self::roots(&ca).ok_or_else(|| Field::ProbeCa.invalid())?,
            pem.as_bytes(),
        )
    }

    /// Explicit loopback-only fixture constructor. Never used by configured listeners.
    pub fn fixture(ca: &[u8], pem: &[u8]) -> StartupResult<Self> {
        let certs = Self::roots(ca).ok_or_else(|| Field::ProbeCa.invalid())?;
        let mut probe = Self::client(certs, pem)?;
        probe.1 = true;
        Ok(probe)
    }

    fn roots(ca: &[u8]) -> Option<Vec<Certificate>> {
        // Reqwest defers parsing its rustls trust anchors until build(). Check
        // them separately so a bad CA is not attributed to the client key.
        let mut roots = RootCertStore::empty();
        let mut certs = Vec::new();
        for der in CertificateDer::pem_slice_iter(ca) {
            let der = der.ok()?;
            certs.push(Certificate::from_der(&der).ok()?);
            roots.add(der).ok()?;
        }
        (!roots.is_empty()).then_some(certs)
    }

    fn client(certs: Vec<Certificate>, pem: &[u8]) -> StartupResult<Self> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let id = Identity::from_pem(pem).map_err(|_| Secret::ProbePem.invalid())?;
        let client = Client::builder()
            .tls_certs_only(certs)
            .identity(id)
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(3))
            .pool_max_idle_per_host(0)
            .tls_info(true)
            .build()
            .map_err(|_| Secret::ProbePem.invalid())?;
        Ok(Self(Some((client, Arc::new(Semaphore::new(8)))), false))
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
            .get(format!(
                "https://{}/snapshot",
                node.endpoint.address().ok_or(Error::Forbidden)?
            ))
            .send()
            .await
            .map_err(|_| Error::Unavailable)?;
        let leaf = response
            .extensions()
            .get::<TlsInfo>()
            .and_then(TlsInfo::peer_certificate)
            .ok_or(Error::Forbidden)?;
        if !node
            .auth_fp
            .as_ref()
            .ok_or(Error::Forbidden)?
            .matches(Fingerprint::hash(leaf).as_str())
        {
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
