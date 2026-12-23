use super::{Error, Probe, Proof, Result, model::*};
use crate::storage::{Gap, LedgerStore, Mark, Reader, RegistryStore, RegistryWriter};
use ipnet::Ipv4Net;
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinHandle,
};

pub fn now() -> Result<i64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Unavailable)?
        .as_secs() as i64)
}

struct Job {
    cmd: Command,
    proof: Option<Proof>,
    reply: oneshot::Sender<Result<Receipt>>,
}
#[derive(Clone)]
pub struct Registry {
    store: Reader,
    queue: mpsc::Sender<Job>,
    allowed: Ipv4Net,
    probe: Probe,
}
pub fn writer(
    store: Reader,
    mut db: impl RegistryWriter,
    allowed: Ipv4Net,
    probe: Probe,
) -> (Registry, JoinHandle<()>) {
    let (queue, mut rx) = mpsc::channel::<Job>(128);
    let worker = tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            let result = match now() {
                Ok(t) => db.execute(&job.cmd, job.proof, t).await,
                Err(e) => Err(e),
            };
            let _ = job.reply.send(result);
        }
    });
    (
        Registry {
            store,
            queue,
            allowed,
            probe,
        },
        worker,
    )
}
impl Registry {
    fn permits(&self, a: SocketAddrV4) -> bool {
        a.port() == 9443
            && self.allowed.contains(a.ip())
            && (a.ip().is_private()
                || (*a.ip() == Ipv4Addr::LOCALHOST && self.allowed.prefix_len() == 32))
    }
    pub async fn list(&self) -> Result<Vec<Node>> {
        let t = now()?;
        let mut nodes = self.store.nodes().await?;
        for n in &mut nodes {
            if (n.state != Lifecycle::Retired && !self.permits(n.snapshot_addr))
                || n.revision.0 == 0
            {
                return Err(Error::Unavailable);
            }
            n.offline = t.saturating_sub(
                n.heartbeat_at
                    .unwrap_or(n.active_at.unwrap_or(n.valid_from)),
            ) >= 90;
        }
        Ok(nodes)
    }
    pub async fn node(&self, id: &NodeId) -> Result<Node> {
        self.list()
            .await?
            .into_iter()
            .find(|n| &n.node_id == id)
            .ok_or(Error::Missing)
    }
    pub async fn edge(&self, id: &NodeId, fp: &Fingerprint) -> Result<Node> {
        if !self.store.matches(id, fp, now()?).await? {
            return Err(Error::Forbidden);
        }
        self.node(id).await.map_err(|_| Error::Unavailable)
    }
    pub async fn watermarks(&self) -> Result<Vec<Mark>> {
        self.store.watermarks().await
    }
    pub async fn gaps(&self) -> Result<Vec<Gap>> {
        self.store.gaps().await
    }
    pub async fn apply(&self, cmd: Command) -> Result<Receipt> {
        let proof = match &cmd.action {
            Action::Create(e, ..) if !self.permits(e.snapshot_addr) => return Err(Error::Invalid),
            Action::Grant(g) if !self.permits(g.snapshot_addr) => return Err(Error::Invalid),
            Action::Approve(_) | Action::Resume(_) => {
                if let Some(receipt) = self.store.previous(&cmd).await? {
                    return Ok(receipt);
                }
                let mut node = self.node(&cmd.id).await?;
                if node.revision != cmd.expected {
                    return Err(Error::Stale {
                        current: node.revision,
                    });
                }
                let t = now()?;
                node.change(&cmd.action, t)?;
                Some(self.probe.check(&node, t).await?)
            }
            _ => None,
        };
        let (reply, rx) = oneshot::channel();
        self.queue
            .try_send(Job { cmd, proof, reply })
            .map_err(|_| Error::Unavailable)?;
        rx.await.map_err(|_| Error::Unavailable)?
    }
}
