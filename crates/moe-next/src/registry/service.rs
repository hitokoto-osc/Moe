use super::{Error, Probe, Proof, Result, model::*};
use crate::collector::Observation;
use crate::storage::Inventory;
use crate::storage::{Gap, LedgerStore, Mark, Reader, RegistryStore, RegistryWriter};
use arc_swap::ArcSwapOption;
use ipnet::Ipv4Net;
use std::sync::Arc;
use std::{
    net::SocketAddrV4,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
};

pub fn now() -> Result<i64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Unavailable)?
        .as_secs() as i64)
}

enum Job {
    Settle(
        Box<crate::ledger::rollup::Batch>,
        oneshot::Sender<Result<crate::ledger::model::State>>,
    ),
    Observe(Box<Observation>, oneshot::Sender<Result<()>>),
    Change {
        cmd: Box<Command>,
        proof: Option<Proof>,
        reply: oneshot::Sender<Result<Receipt>>,
    },
}
#[derive(Clone)]
pub struct Registry {
    store: Reader,
    queue: mpsc::Sender<Job>,
    allowed: Vec<Ipv4Net>,
    probe: Probe,
    changes: watch::Receiver<u64>,
    inventory: Arc<ArcSwapOption<Inventory>>,
}
pub async fn writer(
    store: Reader,
    mut db: impl RegistryWriter,
    allowed: Vec<Ipv4Net>,
    probe: Probe,
) -> (Registry, JoinHandle<()>) {
    let (queue, mut rx) = mpsc::channel::<Job>(128);
    let (publish, changes) = watch::channel(0u64);
    let inventory = Arc::new(ArcSwapOption::from(
        store.inventory().await.ok().map(Arc::new),
    ));
    let cache = inventory.clone();
    let reader = store.clone();
    let worker = tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            match job {
                Job::Settle(batch, reply) => {
                    let result = match now() {
                        Ok(t) => db.settle(*batch, t).await,
                        Err(e) => Err(e),
                    };
                    let _ = reply.send(result);
                }
                Job::Observe(obs, reply) => {
                    let _ = reply.send(db.observe(&obs).await);
                }
                Job::Change { cmd, proof, reply } => {
                    let reload = !matches!(cmd.action, Action::Heartbeat(..) | Action::Grant(..));
                    if reload {
                        cache.store(None);
                    }
                    let result = match now() {
                        Ok(t) => db.execute(&cmd, proof, t).await,
                        Err(e) => Err(e),
                    };
                    if result.is_ok()
                        && !matches!(
                            cmd.action,
                            Action::Heartbeat(..) | Action::Grant(..) | Action::Create(..)
                        )
                    {
                        publish.send_modify(|v| *v = v.wrapping_add(1));
                    }
                    if reload || cache.load().is_none() {
                        cache.store(reader.inventory().await.ok().map(Arc::new));
                    }
                    let _ = reply.send(result);
                }
            }
        }
    });
    (
        Registry {
            store,
            queue,
            changes,
            inventory,
            allowed,
            probe,
        },
        worker,
    )
}
impl Registry {
    pub async fn commit(
        &self,
        b: crate::ledger::rollup::Batch,
    ) -> Result<crate::ledger::model::State> {
        let (reply, rx) = oneshot::channel();
        self.queue
            .send(Job::Settle(Box::new(b), reply))
            .await
            .map_err(|_| Error::Unavailable)?;
        rx.await.map_err(|_| Error::Unavailable)?
    }
    fn permits(&self, a: SocketAddrV4) -> bool {
        a.port() == 9443
            && self.allowed.iter().any(|net| {
                net.contains(a.ip())
                    && (a.ip().is_private() || (a.ip().is_loopback() && net.prefix_len() == 32))
            })
    }
    pub fn inventory(&self) -> Result<Arc<Inventory>> {
        self.inventory.load_full().ok_or(Error::Unavailable)
    }
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.clone()
    }
    pub async fn observe(&self, obs: Observation) -> Result<()> {
        let (reply, rx) = oneshot::channel();
        self.queue
            .send(Job::Observe(Box::new(obs), reply))
            .await
            .map_err(|_| Error::Unavailable)?;
        rx.await.map_err(|_| Error::Unavailable)?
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
            .try_send(Job::Change {
                cmd: Box::new(cmd),
                proof,
                reply,
            })
            .map_err(|_| Error::Unavailable)?;
        rx.await.map_err(|_| Error::Unavailable)?
    }
}
