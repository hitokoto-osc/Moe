use super::{
    database::{Writer, write_options},
    *,
};
use crate::{
    collector::{Anchor, Observation},
    registry::Error,
};
use entity::{
    PollError, anchor_evidence as evidence, anchor_receipts as receipts, node_registry as nodes,
    node_status_cache as status,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, DbBackend, EntityTrait, IntoActiveModel,
    QueryFilter, QuerySelect, Set, TransactionTrait,
};
use std::collections::BTreeMap;

pub(super) async fn record(db: &mut Writer, obs: &Observation) -> Result<()> {
    let backend = db.0.get_database_backend();
    let tx = db.0.begin_with_options(write_options(backend)).await?;
    let node = &obs.node;
    let mut current =
        nodes::Entity::find_by_id((node.node_id.as_str().to_owned(), node.revision.0))
            .filter(nodes::Column::ValidTo.is_null())
            .filter(nodes::Column::State.is_in([Lifecycle::Active, Lifecycle::Draining]))
            .filter(nodes::Column::InstanceId.eq(node.instance()?.as_str()));
    if backend == DbBackend::Postgres {
        current = current.lock_exclusive();
    }
    if current.one(&tx).await?.is_none() {
        return Err(Error::Conflict);
    }
    let mut row = status::Entity::find_by_id(node.node_id.as_str().to_owned())
        .one(&tx)
        .await?
        .ok_or(Error::Unavailable)?
        .into_active_model();
    row.as_of = Set(Some(obs.at));
    row.revision = Set(node.revision.0);
    let error = match &obs.result {
        Err(error) => Some(*error),
        Ok(data) if !archive(&tx, node, &data.anchors).await? => Some(PollError::EvidenceConflict),
        Ok(data) => {
            row.last_ok = Set(Some(obs.at));
            row.durable_at = Set(Some(data.durable_at));
            None
        }
    };
    row.last_error = Set(error);
    row.down_since = Set(error.map(|_| node.down_since.unwrap_or(obs.at)));
    row.update(&tx).await?;
    tx.commit().await?;
    if error == Some(PollError::EvidenceConflict) {
        tracing::error!(
            node = node.node_id.as_str(),
            "conflicting anchor or receipt"
        );
        return Err(Error::Conflict);
    }
    Ok(())
}

// Compare the entire bounded batch before writing anything. A conflict still
// commits the failure status, but never a partial set of anchors.
pub(super) async fn archive(
    tx: &DatabaseTransaction,
    node: &Node,
    anchors: &[Anchor],
) -> Result<bool> {
    if anchors.is_empty() {
        return Ok(true);
    }
    let id = node.node_id.as_str();
    let instance = node.instance()?.as_str();
    let mut samples = BTreeMap::new();
    let mut proofs = BTreeMap::new();
    for anchor in anchors {
        let s = &anchor.sample;
        let d = anchor.durable;
        let bytes = serde_json::to_vec(anchor).map_err(|_| Error::Unavailable)?;
        let evidence = evidence::Model {
            node_id: id.to_owned(),
            instance_id: instance.to_owned(),
            generation: s.generation,
            sampled_at_s: s.sampled_at_s,
            sample_seq: s.sample_seq,
            lifetime: serde_json::to_string(&s.lifetime).map_err(|_| Error::Unavailable)?,
            process: serde_json::to_string(&s.process).map_err(|_| Error::Unavailable)?,
            evidence_hash: Fingerprint::hash(&bytes).as_str().to_owned(),
            receipt_sequence: Some(d.sequence),
        };
        samples.insert((s.generation, s.sampled_at_s), evidence);
        proofs.insert(
            (d.generation, d.sequence),
            receipts::Model {
                node_id: id.to_owned(),
                instance_id: instance.to_owned(),
                generation: d.generation,
                sequence: d.sequence,
                through_sample_seq: d.through_sample_seq,
                last_second: d.last_second,
            },
        );
    }
    use evidence::Column as E;
    use receipts::Column as R;
    let old = evidence::Entity::find()
        .filter(E::NodeId.eq(id))
        .filter(E::InstanceId.eq(instance))
        .filter(E::Generation.is_in(samples.keys().map(|k| k.0)))
        .filter(E::SampledAtS.is_in(samples.keys().map(|k| k.1)))
        .all(tx)
        .await?;
    for row in old {
        if let Some(expected) = samples.remove(&(row.generation, row.sampled_at_s))
            && row != expected
        {
            return Ok(false);
        }
    }
    let old = receipts::Entity::find()
        .filter(R::NodeId.eq(id))
        .filter(R::InstanceId.eq(instance))
        .filter(R::Generation.is_in(proofs.keys().map(|k| k.0)))
        .filter(R::Sequence.is_in(proofs.keys().map(|k| k.1)))
        .all(tx)
        .await?;
    for row in old {
        if let Some(expected) = proofs.remove(&(row.generation, row.sequence))
            && row != expected
        {
            return Ok(false);
        }
    }
    if !proofs.is_empty() {
        receipts::Entity::insert_many(
            proofs
                .into_values()
                .map(|r| r.into_active_model().reset_all()),
        )
        .exec_without_returning(tx)
        .await?;
    }
    if !samples.is_empty() {
        evidence::Entity::insert_many(
            samples
                .into_values()
                .map(|r| r.into_active_model().reset_all()),
        )
        .exec_without_returning(tx)
        .await?;
    }
    Ok(true)
}
