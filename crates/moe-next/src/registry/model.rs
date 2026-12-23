use super::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    net::{SocketAddr, SocketAddrV4},
    num::NonZeroU16,
};
use strum::{Display, EnumString};
use subtle::ConstantTimeEq;

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn label(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control)
}
fn lower_hex<const N: usize>(s: &str) -> bool {
    let mut decoded = [0; N];
    hex::decode_to_slice(s, &mut decoded).is_ok() && hex::encode(decoded) == s
}
macro_rules! checked {
    ($name:ident, $valid:expr) => {
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(try_from = "String")]
        pub struct $name(String);
        impl TryFrom<String> for $name {
            type Error = Error;
            fn try_from(s: String) -> Result<Self> {
                if ($valid)(&s) {
                    Ok(Self(s))
                } else {
                    Err(Error::Invalid)
                }
            }
        }
        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
    };
}
checked!(NodeId, identifier);
checked!(Instance, lower_hex::<16>);
checked!(Fingerprint, lower_hex::<32>);
checked!(CommandKey, |s: &str| (8..=96).contains(&s.len())
    && s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)));
checked!(Label, |s: &str| label(s, 96));
checked!(Reason, |s: &str| label(s, 240));
impl Fingerprint {
    pub fn matches(&self, other: &str) -> bool {
        bool::from(self.as_str().as_bytes().ct_eq(other.as_bytes()))
    }
    pub fn hash(data: &[u8]) -> Self {
        Self(hex::encode(Sha256::digest(data)))
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(try_from = "i64")]
pub struct Revision(pub i64);
impl TryFrom<i64> for Revision {
    type Error = Error;
    fn try_from(n: i64) -> Result<Self> {
        if n < 0 {
            Err(Error::Invalid)
        } else {
            Ok(Self(n))
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, sqlx::Type, EnumString)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
pub enum Mode {
    EdgePush,
    CentralScrape,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, sqlx::Type, EnumString)]
#[strum(serialize_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
pub enum Lifecycle {
    Pending,
    Active,
    Draining,
    Retired,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enrollment {
    pub node_id: NodeId,
    pub name: Label,
    pub region: Label,
    pub server_id: NodeId,
    pub source_id: NodeId,
    pub instance_id: Instance,
    pub snapshot_addr: SocketAddrV4,
    pub mode: Mode,
    pub weight: NonZeroU16,
    pub public: bool,
    pub reason: Reason,
}
#[derive(Deserialize)]
pub struct Manual {
    pub auth_fp: Fingerprint,
    #[serde(flatten)]
    pub enrollment: Enrollment,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub node_id: NodeId,
    pub instance_id: Instance,
    pub source_id: NodeId,
    pub snapshot_addr: SocketAddrV4,
    pub auth_fp: Fingerprint,
    pub token_hash: Fingerprint,
    pub expires_at: i64,
    pub reason: Reason,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beat {
    pub node_id: NodeId,
    pub instance_id: Instance,
    pub version: NodeId,
    pub reason: Reason,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub name: Label,
    pub region: Label,
    pub public: bool,
    pub weight: NonZeroU16,
    pub reason: Reason,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub reason: Reason,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub reason: Reason,
    pub source_verified: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Retirement {
    pub reason: Reason,
    pub traffic_stopped: bool,
    pub tail_confirmed: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rotation {
    pub reason: Reason,
    pub auth_fp: Fingerprint,
}

#[derive(Serialize)]
pub enum Action {
    Grant(Grant),
    Create(Enrollment, Fingerprint, Option<Fingerprint>),
    Heartbeat(Beat, Fingerprint),
    Patch(Edit),
    Approve(Approval),
    Drain(Note),
    Resume(Note),
    Retire(Retirement),
    Delete(Note),
    Rotate(Rotation),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString, sqlx::Type)]
#[strum(serialize_all = "snake_case")]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
pub enum AuditKind {
    Grant,
    Register,
    Create,
    Heartbeat,
    Patch,
    Approve,
    Drain,
    Resume,
    Retire,
    Delete,
    Rotate,
}
impl Action {
    pub fn audit(&self) -> (AuditKind, &Reason) {
        use AuditKind::*;
        match self {
            Self::Grant(g) => (Grant, &g.reason),
            Self::Create(e, _, Some(_)) => (Register, &e.reason),
            Self::Create(e, _, None) => (Create, &e.reason),
            Self::Heartbeat(b, _) => (Heartbeat, &b.reason),
            Self::Patch(e) => (Patch, &e.reason),
            Self::Approve(a) => (Approve, &a.reason),
            Self::Drain(n) => (Drain, &n.reason),
            Self::Resume(n) => (Resume, &n.reason),
            Self::Retire(r) => (Retire, &r.reason),
            Self::Delete(n) => (Delete, &n.reason),
            Self::Rotate(r) => (Rotate, &r.reason),
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Display, EnumString, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum Role {
    Node,
    Central,
    Admin,
    Viewer,
}

#[derive(Serialize)]
pub struct Actor(String);
impl Actor {
    pub fn new(role: Role, id: &NodeId) -> Self {
        Self(format!("{role}/{}", id.as_str()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
#[derive(Serialize)]
pub struct Command {
    pub actor: Actor,
    pub key: CommandKey,
    pub expected: Revision,
    pub id: NodeId,
    pub action: Action,
}
impl Command {
    pub fn digest(&self) -> Result<Fingerprint> {
        Ok(Fingerprint::hash(
            &serde_json::to_vec(self).map_err(|_| Error::Unavailable)?,
        ))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub node_id: NodeId,
    pub revision: Revision,
    pub state: Lifecycle,
}

#[derive(Clone, Serialize, sqlx::FromRow)]
pub struct Node {
    #[sqlx(try_from = "String")]
    pub node_id: NodeId,
    #[sqlx(try_from = "i64")]
    pub revision: Revision,
    #[sqlx(try_from = "String")]
    pub name: Label,
    #[sqlx(try_from = "String")]
    pub region: Label,
    #[sqlx(try_from = "String")]
    pub server_id: NodeId,
    #[sqlx(try_from = "String")]
    pub source_id: NodeId,
    #[sqlx(try_from = "String")]
    pub instance_id: Instance,
    #[sqlx(try_from = "String")]
    pub auth_fp: Fingerprint,
    #[sqlx(try_from = "Address")]
    pub snapshot_addr: SocketAddrV4,
    pub mode: Mode,
    #[sqlx(try_from = "u16")]
    pub weight: NonZeroU16,
    pub public: bool,
    pub state: Lifecycle,
    pub valid_from: i64,
    pub active_at: Option<i64>,
    pub drained_at: Option<i64>,
    pub retired_at: Option<i64>,
    pub heartbeat_at: Option<i64>,
    pub version: Option<String>,
    pub last_ok: Option<i64>,
    pub durable_at: Option<i64>,
    #[sqlx(default)]
    pub offline: bool,
}
#[derive(sqlx::Type)]
#[sqlx(transparent)]
struct Address(String);
impl TryFrom<Address> for SocketAddrV4 {
    type Error = std::net::AddrParseError;
    fn try_from(addr: Address) -> std::result::Result<Self, Self::Error> {
        addr.0.parse()
    }
}
impl Node {
    pub fn target(&self) -> SocketAddr {
        match self.mode {
            Mode::EdgePush => SocketAddr::from(([127, 0, 0, 1], 9108)),
            Mode::CentralScrape => self.snapshot_addr.into(),
        }
    }
    pub fn receipt(&self) -> Receipt {
        Receipt {
            node_id: self.node_id.clone(),
            revision: self.revision,
            state: self.state,
        }
    }
    pub fn new(e: &Enrollment, fp: &Fingerprint, now: i64) -> Self {
        Self {
            node_id: e.node_id.clone(),
            revision: Revision(1),
            name: e.name.clone(),
            region: e.region.clone(),
            server_id: e.server_id.clone(),
            source_id: e.source_id.clone(),
            instance_id: e.instance_id.clone(),
            auth_fp: fp.clone(),
            snapshot_addr: e.snapshot_addr,
            mode: e.mode,
            weight: e.weight,
            public: e.public,
            state: Lifecycle::Pending,
            valid_from: now,
            active_at: None,
            drained_at: None,
            retired_at: None,
            heartbeat_at: None,
            version: None,
            last_ok: None,
            durable_at: None,
            offline: false,
        }
    }
    pub fn change(&mut self, action: &Action, now: i64) -> Result<()> {
        use Lifecycle::*;
        if self.state == Retired || now < self.valid_from {
            return Err(Error::Conflict);
        }
        match (self.state, action) {
            (Pending, Action::Approve(a)) if a.source_verified => {
                self.state = Active;
                self.active_at = Some(now);
            }
            (Active, Action::Drain(_)) => self.state = Draining,
            (Draining, Action::Resume(_)) => self.state = Active,
            (Draining, Action::Retire(r)) if r.traffic_stopped && r.tail_confirmed => {
                self.state = Retired;
                self.drained_at = Some(now);
                self.retired_at = Some(now);
            }
            (Pending, Action::Delete(_)) => {
                self.state = Retired;
                self.retired_at = Some(now);
            }
            (_, Action::Rotate(r)) => self.auth_fp = r.auth_fp.clone(),
            (_, Action::Patch(e)) => {
                self.name = e.name.clone();
                self.region = e.region.clone();
                self.public = e.public;
                self.weight = e.weight;
            }
            _ => return Err(Error::Conflict),
        }
        self.valid_from = now;
        self.revision = Revision(self.revision.0.checked_add(1).ok_or(Error::Conflict)?);
        Ok(())
    }
}
