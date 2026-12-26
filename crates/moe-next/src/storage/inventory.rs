use super::*;
use crate::{registry::Error, tsdb::Machine};
use entity::{node_credentials as creds, node_registry as nodes};
use sea_orm::{EntityTrait, QueryOrder};
use std::collections::HashMap;

#[derive(Default)]
pub struct Inventory {
    push_nodes: HashMap<String, Node>,
    intervals: HashMap<String, Vec<Interval>>,
    credentials: HashMap<String, Vec<(Fingerprint, Option<i64>)>>,
}
struct Interval {
    from: i64,
    to: Option<i64>,
    active: bool,
    mode: Mode,
}
impl Inventory {
    pub fn authorize_push(&self, id: &NodeId, fp: &Fingerprint, now: i64) -> Result<&Node> {
        let n = self
            .push_nodes
            .get(id.as_str())
            .ok_or(Error::Unauthorized)?;
        if !self.credentials.get(id.as_str()).is_some_and(|list| {
            list.iter()
                .any(|(expected, end)| end.is_none_or(|t| now < t) && expected.matches(fp.as_str()))
        }) {
            return Err(Error::Unauthorized);
        }
        Ok(n)
    }
    pub fn allow(&self, id: &NodeId, machine: &Machine, at: i64, now: i64) -> Result<()> {
        let history = self.intervals.get(id.as_str()).ok_or(Error::Forbidden)?;
        let current = history
            .last()
            .filter(|r| r.to.is_none() && r.active)
            .ok_or(Error::Forbidden)?;
        let index = history.partition_point(|r| r.from <= at);
        let row = history
            .get(index.checked_sub(1).ok_or(Error::Forbidden)?)
            .ok_or(Error::Forbidden)?;
        if !row.active || row.to.is_some_and(|end| end <= at) || row.mode != current.mode {
            return Err(Error::Forbidden);
        }
        match (machine, row.mode) {
            (Machine::Central, Mode::CentralScrape) => Ok(()),
            (Machine::Push { id: subject, fp }, Mode::EdgePush) if id == subject => self
                .authorize_push(id, fp, now)
                .map(|_| ())
                .map_err(|_| Error::Forbidden),
            _ => Err(Error::Forbidden),
        }
    }
}
impl Reader {
    pub async fn inventory(&self) -> Result<Inventory> {
        let tx = self.snapshot().await?;
        let mut snapshot = Inventory::default();
        for row in nodes::Entity::find()
            .order_by_asc(nodes::Column::Revision)
            .all(&tx)
            .await?
        {
            let end = row.valid_to;
            let n = read::decode(row, None)?;
            let history = snapshot
                .intervals
                .entry(n.node_id.as_str().to_owned())
                .or_default();
            if history
                .last()
                .is_some_and(|last| last.to != Some(n.valid_from))
                || end.is_some_and(|to| to < n.valid_from)
            {
                return Err(Error::Unavailable);
            }
            history.push(Interval {
                from: n.valid_from,
                to: end,
                active: matches!(n.state, Lifecycle::Active | Lifecycle::Draining),
                mode: n.endpoint.mode(),
            });
            if end.is_none()
                && n.endpoint == EndpointMode::EdgePush
                && n.state != Lifecycle::Retired
            {
                snapshot.push_nodes.insert(n.node_id.as_str().to_owned(), n);
            }
        }
        for credential in creds::Entity::find().all(&tx).await? {
            if credential.kind != entity::CredentialKind::PushToken {
                continue;
            }
            snapshot
                .credentials
                .entry(credential.node_id)
                .or_default()
                .push((credential.auth_fp.try_into()?, credential.expires_at));
        }
        tx.commit().await?;
        Ok(snapshot)
    }
}
