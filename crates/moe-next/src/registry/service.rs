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
    Push(
        NodeId,
        Fingerprint,
        Box<crate::collector::Report>,
        oneshot::Sender<Result<()>>,
    ),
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
    slots: crate::storage::Slots,
}
pub async fn writer(
    store: Reader,
    mut db: crate::storage::Writer,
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
    let slots = crate::storage::Slots::default();
    let active = slots.clone();
    let worker = tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            match job {
                Job::Push(id, fp, report, reply) => {
                    let result = async {
                        let t = now()?;
                        let inventory = cache.load_full().ok_or(Error::Unavailable)?;
                        let node = inventory.authorize_push(&id, &fp, t)?;
                        db.push(&active, node, &fp, *report, t).await
                    }
                    .await;
                    let _ = reply.send(result);
                }
                Job::Settle(batch, reply) => {
                    let result = match now() {
                        Ok(t) => db.settle(*batch, t).await,
                        Err(e) => Err(e),
                    };
                    let _ = reply.send(result);
                }
                Job::Observe(obs, reply) => {
                    // A report can have arrived after a timeout was queued.
                    if obs.node.endpoint == EndpointMode::EdgePush
                        && active.peer(&obs.node, obs.at).is_ok()
                    {
                        let _ = reply.send(Ok(()));
                    } else {
                        let _ = reply.send(db.observe(&obs).await);
                    }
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
                        && matches!(
                            cmd.action,
                            Action::RevokeToken(_) | Action::Delete(_) | Action::Retire(_)
                        )
                    {
                        active.remove(&cmd.id);
                    }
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
            slots,
            allowed,
            probe,
        },
        worker,
    )
}
impl Registry {
    pub(crate) async fn push(
        &self,
        id: NodeId,
        fp: Fingerprint,
        report: crate::collector::Report,
    ) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.queue
            .try_send(Job::Push(id, fp, Box::new(report), tx))
            .map_err(|_| Error::Busy)?;
        rx.await.map_err(|_| Error::Unavailable)?
    }
    pub(crate) fn pushed(
        &self,
        node: &Node,
        t: i64,
    ) -> std::result::Result<crate::collector::Peer, i64> {
        self.slots.peer(node, t)
    }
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
                    && (a.ip().is_private()
                        || (self.probe.allows_fixture()
                            && a.ip().is_loopback()
                            && net.prefix_len() == 32))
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
            if (n.state != Lifecycle::Retired
                && n.endpoint.address().is_some_and(|a| !self.permits(a)))
                || n.revision.0 == 0
            {
                return Err(Error::Unavailable);
            }
            if n.endpoint == EndpointMode::EdgePush {
                self.slots.refresh(n, t);
            } else {
                n.offline = n.last_ok.is_none_or(|ok| !(0..90).contains(&(t - ok)));
            }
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
            Action::Create(e, ..) => {
                if let Some(addr) = EndpointMode::parse(e.mode, e.snapshot_addr)?.address() {
                    if !self.permits(addr) {
                        return Err(Error::Invalid);
                    }
                    if !self.probe.enabled() {
                        return Err(Error::Unavailable);
                    }
                }
                None
            }
            Action::Grant(g) if !self.permits(g.snapshot_addr) => return Err(Error::Invalid),
            Action::Grant(_) if !self.probe.enabled() => return Err(Error::Unavailable),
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
                match node.endpoint {
                    EndpointMode::CentralScrape { .. } => Some(self.probe.check(&node, t).await?),
                    EndpointMode::EdgePush => None,
                }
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
