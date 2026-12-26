use super::{
    database::{Writer, write_options},
    read::{decode, matches, previous},
    *,
};
use crate::registry::Error;
use entity::{
    command_log as log, credential_grants as grants, node_credentials as creds,
    node_registry as nodes, node_status_cache as status,
};
use migration::HEARTBEAT_WINDOW;
use sea_orm::{
    ColumnTrait, DatabaseTransaction, DbBackend, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    Set, TransactionTrait,
    sea_query::{Expr, ExprTrait, OnConflict},
};

impl RegistryWriter for Writer {
    async fn settle(
        &mut self,
        b: crate::ledger::rollup::Batch,
        at: i64,
    ) -> Result<crate::ledger::model::State> {
        self.commit_batch(b, at).await
    }
    async fn observe(&mut self, obs: &crate::collector::Observation) -> Result<()> {
        observation::record(self, obs).await
    }
    async fn execute(&mut self, c: &Command, proof: Option<Proof>, now: i64) -> Result<Receipt> {
        let backend = self.0.get_database_backend();
        let tx = self.0.begin_with_options(write_options(backend)).await?;
        let mut query = nodes::Entity::find()
            .filter(nodes::Column::NodeId.eq(c.id.as_str()))
            .filter(nodes::Column::ValidTo.is_null());
        if backend == DbBackend::Postgres {
            query = query.lock_exclusive()
        }
        let current = query
            .one(&tx)
            .await?
            .map(|row| decode(row, None))
            .transpose()
            .map_err(|_| Error::Unavailable)?;
        if let Action::Heartbeat(_, fp) = &c.action
            && !matches(&tx, &c.id, fp, now).await?
        {
            return Err(Error::Forbidden);
        }
        if let Some(old) = previous(&tx, c).await? {
            return Ok(old);
        }
        let revision = current.as_ref().map_or(Revision(0), |n| n.revision);
        if c.expected != revision {
            return Err(Error::Stale { current: revision });
        }
        let receipt = mutate(&tx, c, current, proof, now).await?;
        audit(&tx, c, &receipt, now).await?;
        tx.commit().await?;
        Ok(receipt)
    }
}

async fn audit(tx: &DatabaseTransaction, c: &Command, receipt: &Receipt, now: i64) -> Result<()> {
    use log::Column as C;
    let (action, reason) = c.action.audit();
    let window = || {
        C::Actor
            .eq(c.actor.as_str())
            .and(C::Action.eq(AuditKind::Heartbeat))
    };
    let seq = if action == AuditKind::Heartbeat {
        let last = log::Entity::find()
            .filter(window())
            .order_by_desc(C::HeartbeatSeq)
            .one(tx)
            .await?;
        Some(
            last.and_then(|m| m.heartbeat_seq)
                .unwrap_or_default()
                .checked_add(1)
                .ok_or(Error::Conflict)?,
        )
    } else {
        None
    };
    log::Entity::insert(log::ActiveModel {
        actor: Set(c.actor.as_str().to_owned()),
        command_key: Set(c.key.as_str().to_owned()),
        digest: Set(c.digest()?.as_str().to_owned()),
        node_id: Set(c.id.as_str().to_owned()),
        action: Set(action),
        reason: Set(reason.as_str().to_owned()),
        before_revision: Set(c.expected.0),
        after_revision: Set(receipt.revision.0),
        receipt: Set(serde_json::to_string(receipt).map_err(|_| Error::Unavailable)?),
        committed_at: Set(now),
        heartbeat_seq: Set(seq),
    })
    .exec_without_returning(tx)
    .await?;
    if let Some(seq) = seq
        && seq > HEARTBEAT_WINDOW
    {
        log::Entity::delete_many()
            .filter(window())
            .filter(C::HeartbeatSeq.lte(seq - HEARTBEAT_WINDOW))
            .exec(tx)
            .await?;
    }
    Ok(())
}

async fn grant(tx: &DatabaseTransaction, g: &Grant, now: i64) -> Result<Receipt> {
    if !(now + 1..=now + 3600).contains(&g.expires_at) {
        return Err(Error::Invalid);
    }
    grants::Entity::insert(grants::ActiveModel {
        token_hash: Set(g.token_hash.as_str().to_owned()),
        node_id: Set(g.node_id.as_str().to_owned()),
        instance_id: Set(g.instance_id.as_str().to_owned()),
        source_id: Set(g.source_id.as_str().to_owned()),
        auth_fp: Set(g.auth_fp.as_str().to_owned()),
        snapshot_addr: Set(g.snapshot_addr.to_string()),
        expires_at: Set(g.expires_at),
        ..Default::default()
    })
    .exec_without_returning(tx)
    .await?;
    Ok(Receipt {
        node_id: g.node_id.clone(),
        revision: Revision(0),
        state: Lifecycle::Pending,
    })
}

async fn consume(
    tx: &DatabaseTransaction,
    e: &Enrollment,
    fp: &Fingerprint,
    hash: &Fingerprint,
    now: i64,
) -> Result<()> {
    use grants::Column as C;
    let result = grants::Entity::update_many()
        .col_expr(C::ConsumedAt, Expr::val(now))
        .filter(C::TokenHash.eq(hash.as_str()))
        .filter(C::NodeId.eq(e.node_id.as_str()))
        .filter(C::InstanceId.eq(e.instance_id.as_ref().ok_or(Error::Invalid)?.as_str()))
        .filter(C::SourceId.eq(e.source_id.as_str()))
        .filter(C::AuthFp.eq(fp.as_str()))
        .filter(C::SnapshotAddr.eq(e.snapshot_addr.ok_or(Error::Invalid)?.to_string()))
        .filter(C::ExpiresAt.gt(now))
        .filter(C::ConsumedAt.is_null())
        .filter(C::RevokedAt.is_null())
        .exec(tx)
        .await?;
    if result.rows_affected != 1 {
        return Err(Error::Forbidden);
    }
    Ok(())
}

async fn update_status(
    tx: &DatabaseTransaction,
    id: &NodeId,
    change: StatusChange<'_>,
) -> Result<()> {
    use status::Column as C;
    let mut row = status::ActiveModel {
        node_id: Set(id.as_str().to_owned()),
        ..Default::default()
    };
    let fields = match change {
        StatusChange::Beat { at, version } => {
            row.heartbeat_at = Set(Some(at));
            row.version = Set(Some(version.as_str().to_owned()));
            vec![C::HeartbeatAt, C::Version]
        }
        StatusChange::Checked(p) => {
            row.last_ok = Set(Some(p.sampled));
            row.durable_at = Set(Some(p.durable_at));
            row.down_since = Set(None);
            row.last_error = Set(None);
            vec![C::LastOk, C::DurableAt, C::DownSince, C::LastError]
        }
    };
    status::Entity::insert(row)
        .on_conflict(
            OnConflict::column(C::NodeId)
                .update_columns(fields)
                .to_owned(),
        )
        .exec_without_returning(tx)
        .await?;
    Ok(())
}
enum StatusChange<'a> {
    Beat { at: i64, version: &'a NodeId },
    Checked(Proof),
}

async fn mutate(
    tx: &DatabaseTransaction,
    c: &Command,
    current: Option<Node>,
    proof: Option<Proof>,
    now: i64,
) -> Result<Receipt> {
    let node = match &c.action {
        Action::Grant(g) if current.is_none() => return grant(tx, g, now).await,
        Action::Create(e, fp, token) if current.is_none() => {
            if let Some(hash) = token {
                consume(tx, e, fp.as_ref().ok_or(Error::Invalid)?, hash, now).await?
            }
            Node::new(e, fp.clone(), now)?
        }
        Action::Grant(_) | Action::Create(..) => return Err(Error::Conflict),
        Action::Heartbeat(b, _) => {
            let n = current.ok_or(Error::Missing)?;
            if n.instance_id.as_ref() != Some(&b.instance_id) || n.state == Lifecycle::Retired {
                return Err(Error::Forbidden);
            }
            update_status(
                tx,
                &n.node_id,
                StatusChange::Beat {
                    at: now,
                    version: &b.version,
                },
            )
            .await?;
            return Ok(n.receipt());
        }
        action => {
            let mut n = current.ok_or(Error::Missing)?;
            n.change(action, now)?;
            if matches!(action, Action::Approve(_) | Action::Resume(_)) {
                let p = match n.endpoint {
                    EndpointMode::CentralScrape { .. } => proof
                        .filter(|p| (0..=10).contains(&(now - p.sampled)))
                        .ok_or(Error::Conflict)?,
                    EndpointMode::EdgePush => super::push::approve(tx, &mut n, now).await?,
                };
                update_status(tx, &n.node_id, StatusChange::Checked(p)).await?;
            }
            if matches!(action, Action::RevokeToken(_) | Action::IssueToken(_)) {
                use status::Column as S;
                // Before approval this row belongs entirely to the old candidate.
                // Keep the bound identity and cursor on all approved nodes.
                if n.state == Lifecycle::Pending {
                    status::Entity::delete_by_id(c.id.as_str().to_owned())
                        .exec(tx)
                        .await?;
                } else {
                    status::Entity::update_many()
                        .filter(S::NodeId.eq(c.id.as_str()))
                        .col_expr(S::PreflightSeenAt, Expr::val(None::<i64>))
                        .exec(tx)
                        .await?;
                }
            }
            if matches!(
                action,
                Action::RevokeToken(_)
                    | Action::Delete(_)
                    | Action::Retire(_)
                    | Action::IssueToken(_)
            ) {
                let mut revoke =
                    creds::Entity::update_many().filter(creds::Column::NodeId.eq(c.id.as_str()));
                // Only a bound instance may overlap credentials. A discarded
                // candidate must never gain PRW access after the next approval.
                if matches!(action, Action::IssueToken(_)) && n.state != Lifecycle::Pending {
                    revoke = revoke.filter(creds::Column::ExpiresAt.is_not_null());
                }
                revoke
                    .col_expr(creds::Column::ExpiresAt, Expr::val(now))
                    .exec(tx)
                    .await?;
            }
            if matches!(action, Action::Rotate(_) | Action::IssueToken(_)) {
                creds::Entity::update_many()
                    .col_expr(creds::Column::ExpiresAt, Expr::val(now + 300))
                    .filter(creds::Column::NodeId.eq(c.id.as_str()))
                    .filter(creds::Column::ExpiresAt.is_null())
                    .exec(tx)
                    .await?;
            }
            use nodes::Column as C;
            let result = nodes::Entity::update_many()
                .col_expr(C::ValidTo, Expr::val(now))
                .filter(C::NodeId.eq(c.id.as_str()))
                .filter(C::Revision.eq(c.expected.0))
                .filter(C::ValidTo.is_null())
                .exec(tx)
                .await?;
            if result.rows_affected != 1 {
                return Err(Error::Conflict);
            }
            n
        }
    };
    if matches!(
        c.action,
        Action::Create(..) | Action::Rotate(_) | Action::IssueToken(_)
    ) && let Some(fp) = &node.auth_fp
    {
        creds::Entity::insert(creds::ActiveModel {
            auth_fp: Set(fp.as_str().to_owned()),
            kind: Set(match node.endpoint {
                EndpointMode::EdgePush => entity::CredentialKind::PushToken,
                EndpointMode::CentralScrape { .. } => entity::CredentialKind::MtlsCert,
            }),
            node_id: Set(c.id.as_str().to_owned()),
            ..Default::default()
        })
        .exec_without_returning(tx)
        .await?;
    }
    nodes::Entity::insert(nodes::ActiveModel {
        node_id: Set(c.id.as_str().to_owned()),
        revision: Set(node.revision.0),
        name: Set(node.name.as_str().to_owned()),
        region: Set(node.region.as_str().to_owned()),
        server_id: Set(node.server_id.as_str().to_owned()),
        instance_id: Set(node.instance_id.as_ref().map(|i| i.as_str().to_owned())),
        snapshot_addr: Set(node.endpoint.address().map(|a| a.to_string())),
        metrics_target: Set(node.target().to_string()),
        mode: Set(node.endpoint.mode()),
        weight: Set(node.weight.get().into()),
        public: Set(node.public.into()),
        auth_fp: Set(node.auth_fp.as_ref().map(|fp| fp.as_str().to_owned())),
        source_id: Set(node.source_id.as_str().to_owned()),
        state: Set(node.state),
        valid_from: Set(now),
        active_at: Set(node.active_at),
        drained_at: Set(node.drained_at),
        retired_at: Set(node.retired_at),
        changed_by: Set(c.actor.as_str().to_owned()),
        reason: Set(c.action.audit().1.as_str().to_owned()),
        ..Default::default()
    })
    .exec_without_returning(tx)
    .await?;
    Ok(node.receipt())
}
