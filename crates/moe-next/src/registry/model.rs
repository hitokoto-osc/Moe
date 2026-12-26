use super::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    net::{SocketAddr, SocketAddrV4},
    num::NonZeroU16,
};
use strum::{Display, EnumString};
use subtle::ConstantTimeEq;
use utoipa::ToSchema;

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
    ($name:ident, $valid:expr, $min:expr, $max:expr $(, $pat:expr)?) => {
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String")]
        pub struct $name(String);
        impl utoipa::PartialSchema for $name {
            fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
                #[allow(unused_mut)]
                let mut builder = utoipa::openapi::schema::ObjectBuilder::new()
                    .schema_type(utoipa::openapi::schema::Type::String)
                    .min_length(Some($min))
                    .max_length(Some($max));
                $(builder = builder.pattern(Some($pat));)?
                builder.into()
            }
        }
        impl utoipa::ToSchema for $name {}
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
checked!(NodeId, identifier, 1, 64, "^[A-Za-z0-9._-]+$");
checked!(Instance, lower_hex::<16>, 32, 32, "^[a-f0-9]{32}$");
checked!(Fingerprint, lower_hex::<32>, 64, 64, "^[a-f0-9]{64}$");
checked!(
    CommandKey,
    |s: &str| (8..=96).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
    8,
    96,
    "^[A-Za-z0-9._-]+$"
);
checked!(Label, |s: &str| label(s, 96), 1, 96);
checked!(Reason, |s: &str| label(s, 240), 1, 240);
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
impl utoipa::PartialSchema for Revision {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::schema::ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::Integer)
            .format(Some(utoipa::openapi::schema::SchemaFormat::KnownFormat(
                utoipa::openapi::schema::KnownFormat::Int64,
            )))
            .minimum(Some(0))
            .into()
    }
}
impl utoipa::ToSchema for Revision {}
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
pub use entity::{AuditKind, Lifecycle, Mode};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum EndpointMode {
    EdgePush,
    CentralScrape {
        #[schema(value_type=String)]
        snapshot_addr: SocketAddrV4,
    },
}
impl EndpointMode {
    pub fn parse(mode: Mode, addr: Option<SocketAddrV4>) -> Result<Self> {
        match (mode, addr) {
            (Mode::EdgePush, None) => Ok(Self::EdgePush),
            (Mode::CentralScrape, Some(snapshot_addr)) => Ok(Self::CentralScrape { snapshot_addr }),
            _ => Err(Error::Invalid),
        }
    }
    pub fn mode(self) -> Mode {
        match self {
            Self::EdgePush => Mode::EdgePush,
            Self::CentralScrape { .. } => Mode::CentralScrape,
        }
    }
    pub fn address(self) -> Option<SocketAddrV4> {
        match self {
            Self::EdgePush => None,
            Self::CentralScrape { snapshot_addr } => Some(snapshot_addr),
        }
    }
}

#[derive(Clone, Serialize, ToSchema)]
pub struct Preflight {
    pub instance_id: Instance,
    pub server_id: NodeId,
    pub pending_import: bool,
    pub lifetime_all: Option<u64>,
    pub seen_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Enrollment {
    pub node_id: NodeId,
    pub name: Label,
    pub region: Label,
    pub server_id: NodeId,
    pub source_id: NodeId,
    pub instance_id: Option<Instance>,
    #[schema(value_type = Option<String>, example = "10.24.0.1:9443")]
    pub snapshot_addr: Option<SocketAddrV4>,
    pub mode: Mode,
    #[schema(value_type = u16, minimum = 1, maximum = 65535)]
    pub weight: NonZeroU16,
    pub public: bool,
    pub reason: Reason,
}
#[derive(Deserialize, ToSchema)]
pub struct Manual {
    pub auth_fp: Option<Fingerprint>,
    #[serde(flatten)]
    pub enrollment: Enrollment,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub node_id: NodeId,
    pub instance_id: Instance,
    pub source_id: NodeId,
    #[schema(value_type = String, example = "10.24.0.1:9443")]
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
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub name: Label,
    pub region: Label,
    pub public: bool,
    #[schema(value_type = u16, minimum = 1, maximum = 65535)]
    pub weight: NonZeroU16,
    pub reason: Reason,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub reason: Reason,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub reason: Reason,
    pub source_verified: bool,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Retirement {
    pub reason: Reason,
    pub traffic_stopped: bool,
    pub tail_confirmed: bool,
}
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Rotation {
    pub reason: Reason,
    pub auth_fp: Fingerprint,
}

#[derive(Serialize)]
pub enum Action {
    Grant(Grant),
    Create(Enrollment, Option<Fingerprint>, Option<Fingerprint>),
    IssueToken(Rotation),
    RevokeToken(Note),
    Heartbeat(Beat, Fingerprint),
    Patch(Edit),
    Approve(Approval),
    Drain(Note),
    Resume(Note),
    Retire(Retirement),
    Delete(Note),
    Rotate(Rotation),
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
            Self::Rotate(r) | Self::IssueToken(r) => (Rotate, &r.reason),
            Self::RevokeToken(n) => (Rotate, &n.reason),
        }
    }
}
#[derive(
    Clone, Copy, Debug, Serialize, Display, EnumString, PartialEq, Eq, strum::EnumIter, ToSchema,
)]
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

#[derive(Clone, Serialize, Deserialize, ToSchema)]
pub struct Receipt {
    pub node_id: NodeId,
    pub revision: Revision,
    pub state: Lifecycle,
}

#[derive(Clone, Serialize, ToSchema)]
#[schema(as=NodeState)]
pub struct Node {
    pub node_id: NodeId,
    pub revision: Revision,
    pub name: Label,
    pub region: Label,
    pub server_id: NodeId,
    pub source_id: NodeId,
    #[serde(skip)]
    pub instance_id: Option<Instance>,
    #[serde(skip)]
    pub auth_fp: Option<Fingerprint>,
    pub endpoint: EndpointMode,
    pub preflight: Option<Preflight>,
    pub last_report_at: Option<i64>,
    #[schema(value_type = u16, minimum = 1, maximum = 65535)]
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
    pub down_since: Option<i64>,
    pub last_error: Option<entity::PollError>,
    pub durable_at: Option<i64>,
    pub offline: bool,
}
/// Preserve the flat display fields for the existing client. Unbound values
/// render as empty strings. Push digests are never exposed as certificates.
#[derive(Serialize, ToSchema)]
#[schema(as=Node)]
pub struct NodeDetail {
    #[serde(flatten)]
    node: Node,
    mode: Mode,
    snapshot_addr: String,
    instance_id: String,
    auth_fp: String,
}
impl From<Node> for NodeDetail {
    fn from(node: Node) -> Self {
        Self {
            mode: node.endpoint.mode(),
            snapshot_addr: node
                .endpoint
                .address()
                .map(|a| a.to_string())
                .unwrap_or_default(),
            instance_id: node
                .instance_id
                .as_ref()
                .map(|i| i.as_str().to_owned())
                .unwrap_or_default(),
            auth_fp: node
                .auth_fp
                .as_ref()
                .filter(|_| node.endpoint != EndpointMode::EdgePush)
                .map(|f| f.as_str().to_owned())
                .unwrap_or_default(),
            node,
        }
    }
}
impl Node {
    pub fn instance(&self) -> Result<&Instance> {
        self.instance_id.as_ref().ok_or(Error::Conflict)
    }

    pub fn target(&self) -> SocketAddr {
        match self.endpoint {
            EndpointMode::EdgePush => SocketAddr::from(([127, 0, 0, 1], 9108)),
            EndpointMode::CentralScrape { snapshot_addr } => snapshot_addr.into(),
        }
    }
    pub fn receipt(&self) -> Receipt {
        Receipt {
            node_id: self.node_id.clone(),
            revision: self.revision,
            state: self.state,
        }
    }
    pub fn new(e: &Enrollment, fp: Option<Fingerprint>, now: i64) -> Result<Self> {
        let endpoint = EndpointMode::parse(e.mode, e.snapshot_addr)?;
        if matches!(endpoint, EndpointMode::EdgePush) != fp.is_none()
            || fp.is_some() != e.instance_id.is_some()
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            node_id: e.node_id.clone(),
            revision: Revision(1),
            name: e.name.clone(),
            region: e.region.clone(),
            server_id: e.server_id.clone(),
            source_id: e.source_id.clone(),
            instance_id: e.instance_id.clone(),
            auth_fp: fp,
            endpoint,
            preflight: None,
            last_report_at: None,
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
            down_since: None,
            last_error: None,
            durable_at: None,
            offline: false,
        })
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
            (_, Action::Rotate(r)) if self.endpoint != EndpointMode::EdgePush => {
                self.auth_fp = Some(r.auth_fp.clone())
            }
            (_, Action::IssueToken(r)) if self.endpoint == EndpointMode::EdgePush => {
                self.auth_fp = Some(r.auth_fp.clone())
            }
            (_, Action::RevokeToken(_)) if self.endpoint == EndpointMode::EdgePush => {
                self.auth_fp = None
            }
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

const TOKEN_PREFIX: &str = "moe_nt_";
#[derive(Serialize)]
pub struct PushToken(zeroize::Zeroizing<String>);
impl PushToken {
    pub fn issue(id: &NodeId) -> Result<(Self, Fingerprint)> {
        let mut random = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::fill(random.as_mut()).map_err(|_| Error::Unavailable)?;
        let mut value = zeroize::Zeroizing::new(format!("{TOKEN_PREFIX}{}_", id.as_str()));
        let suffix = zeroize::Zeroizing::new(hex::encode(random.as_ref()));
        value.push_str(&suffix);
        let hash = Fingerprint::hash(value.as_bytes());
        Ok((Self(value), hash))
    }
    pub fn identify(raw: &str) -> Result<(NodeId, Fingerprint)> {
        let (id, suffix) = raw
            .strip_prefix(TOKEN_PREFIX)
            .and_then(|v| v.rsplit_once('_'))
            .ok_or(Error::Unauthorized)?;
        if !identifier(id)
            || suffix.len() != 64
            || !suffix
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(Error::Unauthorized);
        }
        Ok((NodeId(id.to_owned()), Fingerprint::hash(raw.as_bytes())))
    }
}
#[derive(Serialize, ToSchema)]
pub struct IssuedToken {
    pub receipt: Receipt,
    #[schema(value_type=String)]
    pub token: PushToken,
}
