use super::{
    Reader,
    database::{Writer, write_options},
    read,
};
use crate::{
    collector::{Anchor, Durable, Sample},
    ledger::model::*,
    registry::{Error, Result, model::*},
};
use entity::{
    anchor_evidence as evidence, anchor_receipts as receipts, corrections,
    ledger_publications as publications, lifetime_totals as totals,
    migration_manifests as manifests, node_registry as nodes, settlement_watermarks as marks,
};
use sea_orm::ConnectionTrait;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction as Tx, DbBackend, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Set, TransactionTrait,
    sea_query::ExprTrait,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(super) async fn begin(db: &Writer) -> Result<Tx> {
    Ok(db
        .0
        .begin_with_options(write_options(db.0.get_database_backend()))
        .await?)
}
pub(super) async fn state(tx: &Tx, lock: bool) -> Result<Option<State>> {
    let mut query = marks::Entity::find().order_by_asc(marks::Column::Scope);
    if lock && tx.get_database_backend() == DbBackend::Postgres {
        query = query.lock_exclusive();
    }
    let rows = query.all(tx).await?;
    let balances = totals::Entity::find()
        .order_by_asc(totals::Column::Scope)
        .all(tx)
        .await?;
    let manifests = manifests::Entity::find().limit(2).all(tx).await?;
    if rows.is_empty() && balances.is_empty() && manifests.is_empty() {
        return Ok(None);
    }
    let [manifest] = manifests.as_slice() else {
        return Err(Error::Conflict);
    };
    let hash = Fingerprint::hash(manifest.manifest.as_bytes());
    let first = rows.first().ok_or(Error::Conflict)?;
    let mut result = State {
        generation: first.generation,
        sealed_before: first.sealed_before,
        manifest_hash: hash,
        totals: Totals::default(),
    };
    if rows.len() != balances.len()
        || result.sealed_before < manifest.cutover
        || result.generation < 0
        || result.sealed_before % HOUR != 0
        || manifest.manifest_hash != result.manifest_hash.as_str()
    {
        return Err(Error::Conflict);
    }
    let mut bases = Totals::default();
    for (mark, balance) in rows.into_iter().zip(balances) {
        if mark.scope != balance.scope
            || mark.migration_id != manifest.migration_id
            || mark.manifest_hash != manifest.manifest_hash
            || mark.generation != result.generation
            || mark.sealed_before != result.sealed_before
            || balance.archived_total < balance.base_offset
        {
            return Err(Error::Conflict);
        }
        let scope = Scope::try_from(mark.scope)?;
        bases.0.insert(scope, balance.base_offset);
        result.totals.0.insert(scope, balance.archived_total);
    }
    let frozen: Manifest = decode(&manifest.manifest)?;
    if frozen.base != bases
        || frozen.plan.migration_id.as_str() != manifest.migration_id
        || frozen.plan.cutover != manifest.cutover
        || (result.generation == 0
            && (result.totals != bases || result.sealed_before != manifest.cutover))
    {
        return Err(Error::Conflict);
    }
    bases.check()?;
    result.totals.check()?;
    Ok(Some(result))
}
pub(super) async fn latest(tx: &Tx) -> Result<Option<Confirmation>> {
    let row = publications::Entity::find()
        .order_by_desc(publications::Column::Generation)
        .one(tx)
        .await?;
    row.map(|r| {
        let proof: Confirmation = decode(&r.receipt)?;
        if proof.state.generation != r.generation {
            return Err(Error::Conflict);
        }
        Ok(proof)
    })
    .transpose()
}
pub(super) async fn publish(tx: &Tx, head: &State, proof: &Confirmation, now: i64) -> Result<()> {
    if head != &proof.state
        || proof.confirmed_at > now
        || proof.confirmed_at < head.sealed_before
        || proof.drained_through > proof.confirmed_at
        || proof.drained_through < head.sealed_before
    {
        return Err(Error::Conflict);
    }
    if let Some(old) = latest(tx).await? {
        head.dominates(&old.state)?;
        if old.state == *head {
            return Ok(());
        }
    }
    publications::Entity::insert(publications::ActiveModel {
        generation: Set(head.generation),
        receipt: Set(encode(proof)?),
    })
    .exec_without_returning(tx)
    .await?;
    Ok(())
}
pub(super) async fn advance(tx: &Tx, old: &State, new: &State, now: i64) -> Result<()> {
    new.dominates(old)?;
    for scope in Scope::iter() {
        let key = scope.key();
        use marks::Column as M;
        use totals::Column as T;
        let changed = marks::Entity::update_many()
            .col_expr(M::Generation, new.generation.into())
            .col_expr(M::SealedBefore, new.sealed_before.into())
            .filter(M::Scope.eq(key))
            .filter(M::Generation.eq(old.generation))
            .filter(M::SealedBefore.eq(old.sealed_before))
            .filter(M::ManifestHash.eq(old.manifest_hash.as_str()))
            .exec(tx)
            .await?;
        if changed.rows_affected != 1 {
            return Err(Error::Conflict);
        }
        let updated = totals::Entity::update_many()
            .col_expr(T::ArchivedTotal, new.totals.get(scope)?.into())
            .col_expr(T::UpdatedAt, now.into())
            .filter(T::Scope.eq(key))
            .filter(T::ArchivedTotal.eq(old.totals.get(scope)?))
            .exec(tx)
            .await?;
        if updated.rows_affected != 1 {
            return Err(Error::Conflict);
        }
    }
    Ok(())
}
pub(super) async fn intervals(tx: &Tx, from: i64, to: i64) -> Result<Vec<(Node, i64)>> {
    use nodes::Column as C;
    nodes::Entity::find()
        .filter(C::ValidFrom.lt(to))
        .filter(C::ValidTo.is_null().or(C::ValidTo.gt(from)))
        .filter(C::State.is_in([Lifecycle::Active, Lifecycle::Draining]))
        .order_by_asc(C::NodeId)
        .order_by_asc(C::Revision)
        .all(tx)
        .await?
        .into_iter()
        .map(|row| {
            let end = std::cmp::min(row.valid_to.unwrap_or(to), to);
            Ok((read::decode(row, None)?, end))
        })
        .collect()
}
pub(super) async fn anchors(
    tx: &Tx,
    node: &Node,
    from: i64,
    to: i64,
) -> Result<BTreeMap<i64, Anchor>> {
    use evidence::Column as E;
    use receipts::Column as R;
    let id = node.node_id.as_str();
    let instance = node.instance_id.as_str();
    let rows = evidence::Entity::find()
        .filter(E::NodeId.eq(id))
        .filter(E::InstanceId.eq(instance))
        .filter(E::SampledAtS.between(from, to))
        .all(tx)
        .await?;
    if rows.is_empty() {
        return Ok(BTreeMap::new());
    }
    let proofs: BTreeMap<_, _> = receipts::Entity::find()
        .filter(R::NodeId.eq(id))
        .filter(R::InstanceId.eq(instance))
        .filter(R::Generation.is_in(rows.iter().map(|e| e.generation)))
        .filter(R::Sequence.is_in(rows.iter().filter_map(|e| e.receipt_sequence)))
        .all(tx)
        .await?
        .into_iter()
        .map(|r| ((r.generation, r.sequence), r))
        .collect();
    let mut result = BTreeMap::new();
    for e in rows {
        let receipt = proofs
            .get(&(e.generation, e.receipt_sequence.ok_or(Error::Conflict)?))
            .ok_or(Error::Conflict)?;
        let durable = Durable {
            generation: receipt.generation,
            sequence: receipt.sequence,
            through_sample_seq: receipt.through_sample_seq,
            last_second: receipt.last_second,
        };
        let sample = Sample {
            instance_id: node.instance_id.clone(),
            generation: e.generation,
            sample_seq: e.sample_seq,
            sampled_at_s: e.sampled_at_s,
            lifetime: decode(&e.lifetime)?,
            process: decode(&e.process)?,
            pending_import: false,
        };
        if !sample.valid(durable)
            || sample.sampled_at_s % HOUR != 0
            || durable.through_sample_seq < sample.sample_seq
            || durable.last_second < sample.sampled_at_s
        {
            return Err(Error::Conflict);
        }
        let anchor = Anchor { sample, durable };
        if !Fingerprint::hash(encode(&anchor)?.as_bytes()).matches(&e.evidence_hash)
            || result.insert(e.sampled_at_s, anchor).is_some()
        {
            return Err(Error::Conflict);
        }
    }
    Ok(result)
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    plan: Plan,
    anchors: BTreeMap<String, Anchor>,
    base: Totals,
}
impl Manifest {
    async fn freeze(tx: &Tx, plan: Plan, now: i64) -> Result<Self> {
        let t = plan.cutover;
        if t <= 0 || t > now || t % HOUR != 0 || plan.sources.is_empty() {
            return Err(Error::Invalid);
        }
        let mut origin = BTreeSet::new();
        let mut base = Totals::zero();
        let mut all = BTreeMap::new();
        for (node, _) in intervals(tx, t, t + 1).await? {
            let id = node.node_id.as_str();
            if plan.sources.get(&node.node_id) != Some(&node.source_id)
                || !origin.insert(node.source_id.as_str().to_owned())
            {
                return Err(Error::Conflict);
            }
            let anchor = anchors(tx, &node, t, t)
                .await?
                .remove(&t)
                .ok_or(Error::Conflict)?;
            if anchor.durable.last_second > now {
                return Err(Error::Conflict);
            }
            base.merge(&anchor.sample.lifetime, 1)?;
            if all.insert(id.to_owned(), anchor).is_some() {
                return Err(Error::Conflict);
            }
        }
        if all.len() != plan.sources.len() {
            return Err(Error::Conflict);
        }
        let mut used = BTreeSet::new();
        for fork in &plan.forks {
            if fork.members.len() < 2 {
                return Err(Error::Conflict);
            }
            for (index, id) in fork.members.iter().enumerate() {
                let a = all.get(id.as_str()).ok_or(Error::Conflict)?;
                if !used.insert(id.as_str()) {
                    return Err(Error::Conflict);
                }
                let mut own = Totals::zero();
                own.merge(&a.sample.lifetime, 1)?;
                own.merge(&fork.inherited, -1)?;
                if index > 0 {
                    base.merge(&fork.inherited, -1)?;
                }
            }
        }
        base.check()?;
        Ok(Self {
            plan,
            anchors: all,
            base,
        })
    }
}
impl Writer {
    pub async fn initialize(&mut self, plan: Plan, now: i64) -> Result<State> {
        let tx = begin(self).await?;
        let old = state(&tx, true).await?;
        let frozen = Manifest::freeze(&tx, plan, now).await?;
        let manifest = encode(&frozen)?;
        let hash = Fingerprint::hash(manifest.as_bytes());
        if let Some(current) = old {
            if current.manifest_hash != hash {
                return Err(Error::Conflict);
            }
            tx.commit().await?;
            return Ok(current);
        }
        let id = frozen.plan.migration_id.as_str().to_owned();
        let t = frozen.plan.cutover;
        manifests::Entity::insert(manifests::ActiveModel {
            migration_id: Set(id.clone()),
            manifest_hash: Set(hash.as_str().to_owned()),
            cutover: Set(t),
            manifest: Set(manifest),
        })
        .exec_without_returning(&tx)
        .await?;
        for scope in Scope::iter() {
            let key = scope.key().to_owned();
            let total = frozen.base.get(scope)?;
            totals::Entity::insert(totals::ActiveModel {
                scope: Set(key.clone()),
                base_offset: Set(total),
                archived_total: Set(total),
                updated_at: Set(now),
            })
            .exec_without_returning(&tx)
            .await?;
            marks::Entity::insert(marks::ActiveModel {
                scope: Set(key),
                sealed_before: Set(t),
                generation: Set(0),
                migration_id: Set(id.clone()),
                manifest_hash: Set(hash.as_str().to_owned()),
            })
            .exec_without_returning(&tx)
            .await?;
        }
        let head = state(&tx, false).await?.ok_or(Error::Conflict)?;
        tx.commit().await?;
        Ok(head)
    }
    pub async fn correct(
        &mut self,
        c: Correction,
        receipt: &Confirmation,
        now: i64,
    ) -> Result<State> {
        let tx = begin(self).await?;
        let current = state(&tx, true).await?.ok_or(Error::Conflict)?;
        let key = c.correction_id.as_str().to_owned();
        let mut row = corrections::Model {
            correction_id: key.clone(),
            scope: Scope::Site(c.site).key().to_owned(),
            amount: c.amount,
            evidence_hash: c.evidence_hash.as_str().to_owned(),
            approved_by: c.approved_by.as_str().to_owned(),
            generation: current.generation,
        };
        if let Some(prior) = corrections::Entity::find_by_id(key).one(&tx).await? {
            row.generation = prior.generation;
            if row != prior || row.generation > current.generation {
                return Err(Error::Conflict);
            }
            tx.commit().await?;
            return Ok(current);
        }
        if c.amount <= 0 {
            return Err(Error::Invalid);
        }
        publish(&tx, &current, receipt, now).await?;
        let mut next = current.clone();
        next.generation = current.generation.checked_add(1).ok_or(Error::Conflict)?;
        next.totals.add(c.site, c.amount)?;
        row.generation = next.generation;
        corrections::Entity::insert(row.into_active_model().reset_all())
            .exec_without_returning(&tx)
            .await?;
        advance(&tx, &current, &next, now).await?;
        tx.commit().await?;
        Ok(next)
    }
}
impl Reader {
    pub async fn head(&self) -> Result<Option<State>> {
        let tx = self.snapshot().await?;
        let result = state(&tx, false).await?;
        tx.commit().await?;
        Ok(result)
    }
}
