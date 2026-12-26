//! The registry worker is the only mutator. The public view reads only slots
//! whose evidence was successfully checked and committed by that worker.
use super::{database::write_options, observation::archive, read::preflight, *};
use crate::{
    collector::{PUSH_TTL as FRESH, Peer, Report},
    registry::Error,
};
use entity::{node_registry as nodes, node_status_cache as status};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, IntoActiveModel, QueryFilter,
    Set, TransactionTrait,
};
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    sync::{Arc, RwLock},
};

#[derive(Clone)]
struct Slot {
    at: i64,
    flushed: i64,
    revision: Revision,
    primary: bool,
    seq: (i64, i64),
    hash: Fingerprint,
    anchors: Fingerprint,
    instance: Instance,
    sampled: i64,
    durable: i64,
    peer: Option<Peer>,
}
#[derive(Default, Clone)]
pub(crate) struct Slots(Arc<RwLock<BTreeMap<NodeId, Arc<Slot>>>>);
impl Slots {
    fn get(&self, id: &NodeId) -> Option<Arc<Slot>> {
        self.0.read().ok()?.get(id).cloned()
    }
    pub fn invalidate(&self, action: &Action, receipt: &Receipt) {
        if !matches!(
            action,
            Action::IssueToken(_) | Action::RevokeToken(_) | Action::Delete(_) | Action::Retire(_)
        ) {
            return;
        }
        let Ok(mut slots) = self.0.write() else {
            return;
        };
        let Some(slot) = slots.get_mut(&receipt.node_id) else {
            return;
        };
        // Replaying an old command cannot evict reports accepted after it.
        if slot.revision.0 >= receipt.revision.0 {
            return;
        }
        match receipt.state {
            Lifecycle::Pending | Lifecycle::Retired => {
                slots.remove(&receipt.node_id);
            }
            Lifecycle::Active | Lifecycle::Draining if matches!(action, Action::RevokeToken(_)) => {
                Arc::make_mut(slot).peer = None;
            }
            _ => {}
        }
    }
    pub fn refresh(&self, n: &mut Node, now: i64) {
        let slot = self.get(&n.node_id);
        if let Some(s) = &slot
            && let Some(peer) = &s.peer
            && n.instance_id.as_ref() == Some(&s.instance)
        {
            n.last_report_at = Some(s.at);
            n.last_ok = Some(s.at);
            n.version = Some(peer.version.to_string());
            n.durable_at = Some(s.durable);
        }
        n.offline = n
            .last_report_at
            .is_none_or(|t| !(0..FRESH).contains(&(now - t)))
            || n.auth_fp.is_none();
        if n.offline && matches!(n.state, Lifecycle::Active | Lifecycle::Draining) {
            n.down_since = Some(
                n.last_report_at
                    .map_or(n.valid_from, |t| t + FRESH)
                    .min(now),
            );
        }
    }
    pub fn peer(&self, n: &Node, now: i64) -> std::result::Result<Peer, i64> {
        self.get(&n.node_id)
            .filter(|s| {
                n.auth_fp.is_some()
                    && n.instance_id.as_ref() == Some(&s.instance)
                    && (0..FRESH).contains(&(now - s.at))
            })
            .and_then(|s| s.peer.clone())
            .ok_or_else(|| n.down_since.unwrap_or(now))
    }
}

pub(super) async fn approve(tx: &DatabaseTransaction, n: &mut Node, now: i64) -> Result<Proof> {
    let row = status::Entity::find_by_id(n.node_id.as_str().to_owned())
        .one(tx)
        .await?
        .ok_or(Error::Conflict)?;
    let check = preflight(&row)?.ok_or(Error::Conflict)?;
    if n.auth_fp.is_none()
        || check.pending_import
        || check.lifetime_all.is_none()
        || check.server_id != n.server_id
        || !(0..=FRESH).contains(&(now - check.seen_at))
        || n.instance_id
            .as_ref()
            .is_some_and(|id| id != &check.instance_id)
    {
        return Err(Error::Conflict);
    }
    if nodes::Entity::find()
        .filter(nodes::Column::InstanceId.eq(check.instance_id.as_str()))
        .filter(nodes::Column::NodeId.ne(n.node_id.as_str()))
        .one(tx)
        .await?
        .is_some()
    {
        return Err(Error::Conflict);
    }
    n.instance_id = Some(check.instance_id);
    Ok(Proof {
        sampled: check.seen_at,
        durable_at: row.durable_at.ok_or(Error::Conflict)?,
    })
}

fn advances(new: (i64, i64), hash: &Fingerprint, old: (i64, i64), old_hash: &str) -> Result<bool> {
    match new.cmp(&old) {
        Ordering::Greater => Ok(true),
        Ordering::Less => Ok(false),
        Ordering::Equal if hash.matches(old_hash) => Ok(false),
        Ordering::Equal => Err(Error::Conflict),
    }
}
impl Writer {
    pub(crate) async fn push(
        &mut self,
        slots: &Slots,
        node: &Node,
        fp: &Fingerprint,
        r: Report,
        now: i64,
    ) -> Result<()> {
        let pending = node.state == Lifecycle::Pending;
        if node.server_id != r.peer.server_id
            || node
                .instance_id
                .as_ref()
                .is_some_and(|id| id != &r.instance)
            || (!pending && (node.instance_id.is_none() || r.lifetime.is_none()))
        {
            return Err(Error::Conflict);
        }
        let primary = node
            .auth_fp
            .as_ref()
            .is_some_and(|expected| expected.matches(fp.as_str()));
        if pending && !primary {
            return Err(Error::Forbidden);
        }
        let seq = (r.generation, r.seq);
        let old = slots.get(&node.node_id);
        if let Some(s) = &old {
            if s.instance != r.instance {
                return Err(Error::Conflict);
            }
            if !advances(seq, &r.hash, s.seq, s.hash.as_str())? {
                return Ok(());
            }
            if r.sampled < s.sampled || now < s.at || r.durable.last_second < s.durable {
                return Err(Error::Conflict);
            }
        }
        if !(now - 90..=now + 5).contains(&r.sampled) {
            return Err(Error::Invalid);
        }
        // Pending approvals and draining resumes read proof inside the
        // writer transaction. Never let batching age out a live proof.
        let checkpoint = node.state != Lifecycle::Active
            || old.as_ref().is_none_or(|s| {
                s.peer.is_none()
                    || s.revision != node.revision
                    || (primary && !s.primary)
                    || s.anchors != r.anchor_hash
                    || now - s.flushed >= FRESH
            });
        if checkpoint {
            let tx = self
                .0
                .begin_with_options(write_options(self.0.get_database_backend()))
                .await?;
            let id = node.node_id.as_str().to_owned();
            let stored = status::Entity::find_by_id(id.clone()).one(&tx).await?;
            let fresh = stored.is_none();
            let mut row = if let Some(row) = stored {
                if let (Some(g), Some(q), Some(hash)) = (
                    row.last_generation,
                    row.last_sample_seq,
                    row.last_payload_hash.as_deref(),
                ) && !advances(seq, &r.hash, (g, q), hash)?
                {
                    return Ok(());
                }
                if row
                    .preflight_instance_id
                    .as_deref()
                    .is_some_and(|v| v != r.instance.as_str())
                    || row.durable_at.is_some_and(|d| r.durable.last_second < d)
                    || row.last_report_at.is_some_and(|t| now < t)
                {
                    return Err(Error::Conflict);
                }
                row.into_active_model()
            } else {
                status::ActiveModel {
                    node_id: Set(id),
                    ..Default::default()
                }
            };
            if !pending {
                if old
                    .as_ref()
                    .is_none_or(|s| s.peer.is_none() || s.anchors != r.anchor_hash)
                    && !archive(&tx, node, &r.anchors).await?
                {
                    return Err(Error::Conflict);
                }
                row.last_ok = Set(Some(now));
                row.down_since = Set(None);
                row.last_error = Set(None);
            }
            if primary {
                row.preflight_instance_id = Set(Some(r.instance.as_str().to_owned()));
                row.preflight_server_id = Set(Some(r.peer.server_id.as_str().to_owned()));
                row.preflight_lifetime_all = Set(r.lifetime.map(|v| v.to_string()));
                row.preflight_pending_import = Set(Some(i64::from(r.lifetime.is_none())));
                row.preflight_seen_at = Set(Some(now));
            }
            row.last_report_at = Set(Some(now));
            row.durable_at = Set(Some(r.durable.last_second));
            row.revision = Set(node.revision.0);
            row.as_of = Set(Some(now));
            row.last_generation = Set(Some(r.generation));
            row.last_sample_seq = Set(Some(r.seq));
            row.last_payload_hash = Set(Some(r.hash.as_str().to_owned()));
            row.version = Set(Some(r.peer.version.to_string()));
            if fresh {
                row.insert(&tx).await?;
            } else {
                row.update(&tx).await?;
            }
            tx.commit().await?;
        }
        let next = Slot {
            at: now,
            flushed: if checkpoint {
                now
            } else {
                old.as_ref().ok_or(Error::Unavailable)?.flushed
            },
            seq,
            revision: node.revision,
            primary,
            hash: r.hash,
            anchors: r.anchor_hash,
            instance: r.instance,
            sampled: r.sampled,
            durable: r.durable.last_second,
            peer: (!pending).then_some(r.peer),
        };
        slots
            .0
            .write()
            .map_err(|_| Error::Unavailable)?
            .insert(node.node_id.clone(), Arc::new(next));
        Ok(())
    }
}
