use super::*;
use crate::registry::Error;
use sqlx::{
    SqliteConnection, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{path::Path, time::Duration};

#[derive(Clone)]
pub struct Reader(SqlitePool);
pub struct Writer(SqlitePool);
const HEARTBEAT_WINDOW: i64 = 32;

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        if e.as_database_error()
            .is_some_and(|d| d.is_unique_violation())
        {
            Self::Conflict
        } else {
            Self::Unavailable
        }
    }
}
pub async fn open(path: &Path) -> Result<(Reader, Writer)> {
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .busy_timeout(Duration::from_secs(3))
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(4))
        .connect_with(
            opts.clone()
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .synchronous(SqliteSynchronous::Full),
        )
        .await?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let version = sqlx::query_scalar::<_, i64>("PRAGMA user_version")
        .fetch_one(&mut *tx)
        .await?;
    if !(0..=2).contains(&version) {
        return Err(Error::Unavailable);
    }
    if version == 0 {
        sqlx::raw_sql(include_str!("../../migrations/001.sql"))
            .execute(&mut *tx)
            .await?;
    }
    if version < 2 {
        sqlx::raw_sql(include_str!("../../migrations/002.sql"))
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM command_log WHERE rowid IN (
            SELECT id FROM (SELECT rowid AS id,ROW_NUMBER() OVER (PARTITION BY actor ORDER BY rowid DESC) AS rank
                FROM command_log WHERE action=?) WHERE rank>?)")
            .bind(AuditKind::Heartbeat).bind(HEARTBEAT_WINDOW).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let reader = SqlitePoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(4))
        .connect_with(opts.read_only(true))
        .await?;
    Ok((Reader(reader), Writer(pool)))
}
const NODES: &str = "SELECT n.*,s.heartbeat_at,s.version,s.last_ok,s.durable_at
    FROM node_registry n LEFT JOIN node_status_cache s USING(node_id) WHERE n.valid_to IS NULL";

async fn previous(db: &mut SqliteConnection, c: &Command) -> Result<Option<Receipt>> {
    let row = sqlx::query_as::<_, (String, String)>(
        "SELECT digest,receipt FROM command_log WHERE actor=? AND command_key=?",
    )
    .bind(c.actor.as_str())
    .bind(c.key.as_str())
    .fetch_optional(db)
    .await?;
    let Some((hash, receipt)) = row else {
        return Ok(None);
    };
    if !c.digest()?.matches(&hash) {
        return Err(Error::Conflict);
    }
    Ok(Some(
        serde_json::from_str(&receipt).map_err(|_| Error::Unavailable)?,
    ))
}
async fn matches(
    db: &mut SqliteConnection,
    id: &NodeId,
    fp: &Fingerprint,
    now: i64,
) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM node_credentials WHERE node_id=? AND auth_fp=?
        AND (expires_at IS NULL OR expires_at>?))",
    )
    .bind(id.as_str())
    .bind(fp.as_str())
    .bind(now)
    .fetch_one(db)
    .await?)
}
impl RegistryStore for Reader {
    async fn nodes(&self) -> Result<Vec<Node>> {
        let mut tx = self.0.begin().await?;
        let nodes = sqlx::query_as::<_, Node>(&format!("{NODES} ORDER BY n.node_id"))
            .fetch_all(&mut *tx)
            .await?;
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM command_log WHERE action IN (?,?)")
                .bind(AuditKind::Register)
                .bind(AuditKind::Create)
                .fetch_one(&mut *tx)
                .await?;
        if count != nodes.len() as i64 {
            return Err(Error::Unavailable);
        }
        tx.commit().await?;
        Ok(nodes)
    }
    async fn previous(&self, c: &Command) -> Result<Option<Receipt>> {
        previous(&mut *self.0.acquire().await?, c).await
    }
    async fn matches(&self, id: &NodeId, fp: &Fingerprint, now: i64) -> Result<bool> {
        matches(&mut *self.0.acquire().await?, id, fp, now).await
    }
}
impl LedgerStore for Reader {
    async fn watermarks(&self) -> Result<Vec<Mark>> {
        Ok(
            sqlx::query_as("SELECT * FROM settlement_watermarks ORDER BY scope")
                .fetch_all(&self.0)
                .await?,
        )
    }
    async fn gaps(&self) -> Result<Vec<Gap>> {
        Ok(sqlx::query_as(
            "SELECT node_id,site,hour_utc,observed_s,expected_s FROM hourly_rollups
            WHERE NOT finalizable ORDER BY hour_utc DESC,node_id,site LIMIT 744",
        )
        .fetch_all(&self.0)
        .await?)
    }
}

impl RegistryWriter for Writer {
    async fn execute(&mut self, c: &Command, proof: Option<Proof>, now: i64) -> Result<Receipt> {
        let mut tx = self.0.begin_with("BEGIN IMMEDIATE").await?;
        if let Action::Heartbeat(_, fp) = &c.action
            && !matches(&mut tx, &c.id, fp, now).await?
        {
            return Err(Error::Forbidden);
        }
        if let Some(old) = previous(&mut tx, c).await? {
            return Ok(old);
        }
        let current = sqlx::query_as::<_, Node>(&format!("{NODES} AND n.node_id=?"))
            .bind(c.id.as_str())
            .fetch_optional(&mut *tx)
            .await?;
        let revision = current.as_ref().map_or(Revision(0), |n| n.revision);
        if c.expected != revision {
            return Err(Error::Stale { current: revision });
        }
        let receipt = mutate(&mut tx, c, current, proof, now).await?;
        let (action, reason) = c.action.audit();
        sqlx::query("INSERT INTO command_log(actor,command_key,digest,node_id,action,reason,before_revision,after_revision,receipt,committed_at)
            VALUES(?,?,?,?,?,?,?,?,?,?)")
            .bind(c.actor.as_str()).bind(c.key.as_str()).bind(c.digest()?.as_str()).bind(c.id.as_str()).bind(action)
            .bind(reason.as_str()).bind(revision.0).bind(receipt.revision.0)
            .bind(serde_json::to_string(&receipt).map_err(|_|Error::Unavailable)?).bind(now)
            .execute(&mut *tx).await?;
        if action == AuditKind::Heartbeat {
            // Order by insertion even when a burst arrives in the same second.
            sqlx::query("DELETE FROM command_log WHERE rowid IN (
                SELECT rowid FROM command_log WHERE actor=? AND action=? ORDER BY rowid DESC LIMIT -1 OFFSET ?)")
                .bind(c.actor.as_str()).bind(action).bind(HEARTBEAT_WINDOW).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(receipt)
    }
}
async fn mutate(
    db: &mut SqliteConnection,
    c: &Command,
    current: Option<Node>,
    proof: Option<Proof>,
    now: i64,
) -> Result<Receipt> {
    let node = match &c.action {
        Action::Grant(g) if current.is_none() => {
            if !(now + 1..=now + 3600).contains(&g.expires_at) {
                return Err(Error::Invalid);
            }
            sqlx::query("INSERT INTO credential_grants(token_hash,node_id,instance_id,source_id,auth_fp,snapshot_addr,expires_at)
                VALUES(?,?,?,?,?,?,?)")
                .bind(g.token_hash.as_str()).bind(g.node_id.as_str()).bind(g.instance_id.as_str())
                .bind(g.source_id.as_str()).bind(g.auth_fp.as_str()).bind(g.snapshot_addr.to_string()).bind(g.expires_at)
                .execute(&mut *db).await?;
            return Ok(Receipt {
                node_id: g.node_id.clone(),
                revision: Revision(0),
                state: Lifecycle::Pending,
            });
        }
        Action::Create(e, fp, token) if current.is_none() => {
            if let Some(hash) = token {
                let changed=sqlx::query("UPDATE credential_grants SET consumed_at=? WHERE token_hash=? AND node_id=?
                    AND instance_id=? AND source_id=? AND auth_fp=? AND snapshot_addr=? AND expires_at>?
                    AND consumed_at IS NULL AND revoked_at IS NULL")
                    .bind(now).bind(hash.as_str()).bind(e.node_id.as_str()).bind(e.instance_id.as_str())
                    .bind(e.source_id.as_str()).bind(fp.as_str()).bind(e.snapshot_addr.to_string()).bind(now)
                    .execute(&mut *db).await?.rows_affected();
                if changed != 1 {
                    return Err(Error::Forbidden);
                }
            }
            Node::new(e, fp, now)
        }
        Action::Grant(_) | Action::Create(..) => return Err(Error::Conflict),
        Action::Heartbeat(b, _) => {
            let n = current.ok_or(Error::Missing)?;
            if n.instance_id != b.instance_id || n.state == Lifecycle::Retired {
                return Err(Error::Forbidden);
            }
            sqlx::query("INSERT INTO node_status_cache(node_id,heartbeat_at,version) VALUES(?,?,?)
                ON CONFLICT(node_id) DO UPDATE SET heartbeat_at=excluded.heartbeat_at,version=excluded.version")
                .bind(n.node_id.as_str()).bind(now).bind(b.version.as_str()).execute(&mut *db).await?;
            return Ok(n.receipt());
        }
        action => {
            let mut n = current.ok_or(Error::Missing)?;
            n.change(action, now)?;
            if matches!(action, Action::Approve(_) | Action::Resume(_)) {
                let p = proof
                    .filter(|p| now - p.sampled <= 10)
                    .ok_or(Error::Conflict)?;
                sqlx::query("INSERT INTO node_status_cache(node_id,last_ok,durable_at) VALUES(?,?,?)
                    ON CONFLICT(node_id) DO UPDATE SET last_ok=excluded.last_ok,durable_at=excluded.durable_at")
                    .bind(n.node_id.as_str()).bind(p.sampled).bind(p.durable_at).execute(&mut *db).await?;
            }
            if matches!(action, Action::Rotate(_)) {
                sqlx::query("UPDATE node_credentials SET expires_at=? WHERE node_id=? AND expires_at IS NULL")
                    .bind(now+300).bind(n.node_id.as_str()).execute(&mut *db).await?;
            }
            sqlx::query("UPDATE node_registry SET valid_to=? WHERE node_id=? AND valid_to IS NULL")
                .bind(now)
                .bind(n.node_id.as_str())
                .execute(&mut *db)
                .await?;
            n
        }
    };
    if matches!(c.action, Action::Create(..) | Action::Rotate(_)) {
        sqlx::query("INSERT INTO node_credentials(auth_fp,node_id) VALUES(?,?)")
            .bind(node.auth_fp.as_str())
            .bind(node.node_id.as_str())
            .execute(&mut *db)
            .await?;
    }
    sqlx::query("INSERT INTO node_registry(node_id,revision,name,region,server_id,instance_id,snapshot_addr,metrics_target,
        mode,weight,public,auth_fp,source_id,state,valid_from,active_at,drained_at,retired_at,changed_by,reason)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(node.node_id.as_str()).bind(node.revision.0).bind(node.name.as_str()).bind(node.region.as_str())
        .bind(node.server_id.as_str()).bind(node.instance_id.as_str()).bind(node.snapshot_addr.to_string())
        .bind(node.target().to_string()).bind(node.mode).bind(node.weight.get()).bind(node.public)
        .bind(node.auth_fp.as_str()).bind(node.source_id.as_str()).bind(node.state).bind(now)
        .bind(node.active_at).bind(node.drained_at).bind(node.retired_at)
        .bind(c.actor.as_str()).bind(c.action.audit().1.as_str()).execute(&mut *db).await?;
    Ok(node.receipt())
}
