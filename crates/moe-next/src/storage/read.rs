use super::*;
use crate::registry::Error;
use entity::{
    command_log as log, hourly_rollups as hours, node_credentials as creds, node_registry as nodes,
    node_status_cache as status, settlement_watermarks as marks,
};
use sea_orm::sea_query::ExprTrait;
use sea_orm::{
    AccessMode, ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, IsolationLevel, QueryFilter,
    QueryOrder, QuerySelect, TransactionTrait,
};
use std::collections::HashMap;

pub(super) async fn previous(db: &impl ConnectionTrait, c: &Command) -> Result<Option<Receipt>> {
    let Some(record) =
        log::Entity::find_by_id((c.actor.as_str().to_owned(), c.key.as_str().to_owned()))
            .one(db)
            .await?
    else {
        return Ok(None);
    };
    if !c.digest()?.matches(&record.digest) {
        return Err(Error::Conflict);
    }
    serde_json::from_str(&record.receipt)
        .map(Some)
        .map_err(|_| Error::Unavailable)
}
pub(super) async fn matches(
    db: &impl ConnectionTrait,
    id: &NodeId,
    fp: &Fingerprint,
    now: i64,
) -> Result<bool> {
    use creds::Column as C;
    Ok(creds::Entity::find()
        .filter(C::NodeId.eq(id.as_str()))
        .filter(C::Kind.eq(entity::CredentialKind::MtlsCert))
        .filter(C::AuthFp.eq(fp.as_str()))
        .filter(C::ExpiresAt.is_null().or(C::ExpiresAt.gt(now)))
        .one(db)
        .await?
        .is_some())
}
pub(super) fn preflight(row: &status::Model) -> Result<Option<Preflight>> {
    let Some(seen_at) = row.preflight_seen_at else {
        return Ok(None);
    };
    Ok(Some(Preflight {
        seen_at,
        server_id: row
            .preflight_server_id
            .clone()
            .ok_or(Error::Unavailable)?
            .try_into()?,
        instance_id: row
            .preflight_instance_id
            .clone()
            .ok_or(Error::Unavailable)?
            .try_into()?,
        pending_import: row.preflight_pending_import.ok_or(Error::Unavailable)? != 0,
        lifetime_all: row
            .preflight_lifetime_all
            .as_ref()
            .map(|s| s.parse())
            .transpose()
            .map_err(|_| Error::Unavailable)?,
    }))
}
pub(super) fn decode(row: nodes::Model, health: Option<status::Model>) -> Result<Node> {
    let health = health.as_ref();
    let node = Node {
        node_id: row.node_id.try_into()?,
        revision: row.revision.try_into()?,
        name: row.name.try_into()?,
        region: row.region.try_into()?,
        server_id: row.server_id.try_into()?,
        source_id: row.source_id.try_into()?,
        instance_id: row.instance_id.map(Instance::try_from).transpose()?,
        auth_fp: row.auth_fp.map(Fingerprint::try_from).transpose()?,
        endpoint: EndpointMode::parse(
            row.mode,
            row.snapshot_addr
                .map(|s| s.parse())
                .transpose()
                .map_err(|_| Error::Unavailable)?,
        )?,
        preflight: health
            .filter(|_| row.state == Lifecycle::Pending)
            .map(preflight)
            .transpose()?
            .flatten(),
        last_report_at: health.and_then(|h| h.last_report_at),
        weight: u16::try_from(row.weight)
            .ok()
            .and_then(std::num::NonZeroU16::new)
            .ok_or(Error::Unavailable)?,
        public: match row.public {
            0 => false,
            1 => true,
            _ => return Err(Error::Unavailable),
        },
        state: row.state,
        valid_from: row.valid_from,
        active_at: row.active_at,
        drained_at: row.drained_at,
        retired_at: row.retired_at,
        heartbeat_at: health.and_then(|s| s.heartbeat_at),
        version: health.and_then(|s| s.version.clone()),
        last_ok: health.and_then(|s| s.last_ok),
        down_since: health.and_then(|s| s.down_since),
        last_error: health.and_then(|s| s.last_error),
        durable_at: health.and_then(|s| s.durable_at),
        offline: false,
    };
    if matches!(node.state, Lifecycle::Active | Lifecycle::Draining) && node.instance_id.is_none()
        || (matches!(node.endpoint, EndpointMode::CentralScrape { .. })
            && (node.auth_fp.is_none() || node.instance_id.is_none()))
        || row.metrics_target != node.target().to_string()
    {
        return Err(Error::Unavailable);
    }
    Ok(node)
}
impl RegistryStore for Reader {
    async fn nodes(&self) -> Result<Vec<Node>> {
        let tx = if self.0.get_database_backend() == DbBackend::Postgres {
            self.0
                .begin_with_config(
                    Some(IsolationLevel::RepeatableRead),
                    Some(AccessMode::ReadOnly),
                )
                .await?
        } else {
            self.0.begin().await?
        };
        let rows = nodes::Entity::find()
            .filter(nodes::Column::ValidTo.is_null())
            .order_by_asc(nodes::Column::NodeId)
            .all(&tx)
            .await?;
        let ids = log::Entity::find()
            .select_only()
            .column(log::Column::NodeId)
            .filter(log::Column::Action.is_in([AuditKind::Register, AuditKind::Create]))
            .order_by_asc(log::Column::NodeId)
            .into_tuple::<String>()
            .all(&tx)
            .await?;
        if rows.iter().map(|n| &n.node_id).ne(ids.iter()) {
            return Err(Error::Unavailable);
        }
        let mut health: HashMap<_, _> = status::Entity::find()
            .all(&tx)
            .await?
            .into_iter()
            .map(|s| (s.node_id.clone(), s))
            .collect();
        tx.commit().await?;
        rows.into_iter()
            .map(|r| {
                let h = health.remove(&r.node_id);
                decode(r, h).map_err(|_| Error::Unavailable)
            })
            .collect()
    }
    async fn previous(&self, c: &Command) -> Result<Option<Receipt>> {
        previous(&self.0, c).await
    }
    async fn matches(&self, id: &NodeId, fp: &Fingerprint, now: i64) -> Result<bool> {
        matches(&self.0, id, fp, now).await
    }
}
impl LedgerStore for Reader {
    async fn watermarks(&self) -> Result<Vec<Mark>> {
        let tx = self.snapshot().await?;
        let published_generation = book::latest(&tx).await?.map(|p| p.state.generation);
        let rows = marks::Entity::find()
            .order_by_asc(marks::Column::Scope)
            .all(&tx)
            .await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|row| Mark {
                scope: row.scope,
                sealed_before: row.sealed_before,
                generation: row.generation,
                migration_id: row.migration_id,
                manifest_hash: row.manifest_hash,
                published_generation,
                awaiting_backup: Some(row.generation) != published_generation,
            })
            .collect())
    }
    async fn gaps(&self) -> Result<Vec<Gap>> {
        use hours::Column as C;
        Ok(hours::Entity::find()
            .filter(C::Finalizable.eq(0))
            .order_by_desc(C::HourUtc)
            .order_by_asc(C::NodeId)
            .order_by_asc(C::Site)
            .limit(744)
            .into_model::<Gap>()
            .all(&self.0)
            .await?)
    }
}
