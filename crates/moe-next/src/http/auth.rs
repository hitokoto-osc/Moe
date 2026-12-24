use super::{Control, error::HttpError};
use crate::{
    config::AdminOrigin,
    registry::{Error, Result, model::*},
};
use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Request},
    http::{HeaderMap, HeaderName, HeaderValue, Method, header, request::Parts},
};
use headers::{Authorization, ETag, HeaderMapExt, authorization::Bearer};
use hmac::{Hmac, Mac};
use serde::{Serialize, de::DeserializeOwned};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use utoipa::ToSchema;
use zeroize::Zeroizing;

const GATEWAY_KEY: HeaderName = HeaderName::from_static("x-moe-gateway-key");
const SUBJECT: HeaderName = HeaderName::from_static("x-moe-subject");
const ROLE: HeaderName = HeaderName::from_static("x-moe-role");
const FINGERPRINT: HeaderName = HeaderName::from_static("x-moe-fingerprint");
const SESSION: HeaderName = HeaderName::from_static("x-moe-session");
const CSRF: HeaderName = HeaderName::from_static("x-csrf-token");
const IDEMPOTENCY: HeaderName = HeaderName::from_static("idempotency-key");

/// Authentication fields are singletons. Never select one of several values.
pub(super) fn single(h: &HeaderMap, name: HeaderName) -> Option<&HeaderValue> {
    let mut values = h.get_all(name).iter();
    let value = values.next()?;
    (!value.is_empty() && values.next().is_none()).then_some(value)
}
fn text(h: &HeaderMap, name: HeaderName) -> Result<&str> {
    single(h, name)
        .and_then(|s| s.to_str().ok())
        .ok_or(Error::Unauthorized)
}

struct SecretBytes(Zeroizing<[u8; 32]>);
impl TryFrom<&str> for SecretBytes {
    type Error = Error;
    fn try_from(raw: &str) -> Result<Self> {
        let mut key = Zeroizing::new([0; 32]);
        hex::decode_to_slice(raw, key.as_mut()).map_err(|_| Error::Invalid)?;
        let encoded = Zeroizing::new(hex::encode(key.as_ref()));
        if !bool::from(raw.as_bytes().ct_eq(encoded.as_bytes())) {
            return Err(Error::Invalid);
        }
        Ok(Self(key))
    }
}
pub struct Gateway {
    key: SecretBytes,
    origin: AdminOrigin,
    central: Option<Fingerprint>,
}
impl Gateway {
    pub fn new(
        raw: Zeroizing<String>,
        origin: AdminOrigin,
        central: Option<Fingerprint>,
    ) -> Result<Self> {
        Ok(Self {
            key: SecretBytes::try_from(raw.as_str())?,
            origin,
            central,
        })
    }
    fn identity(&self, h: &HeaderMap) -> Result<(Role, NodeId)> {
        let supplied =
            SecretBytes::try_from(text(h, GATEWAY_KEY)?).map_err(|_| Error::Unauthorized)?;
        if !bool::from(supplied.0.as_ref().ct_eq(self.key.0.as_ref())) {
            return Err(Error::Unauthorized);
        }
        let role = text(h, ROLE)?
            .parse::<Role>()
            .map_err(|_| Error::Forbidden)?;
        let id = text(h, SUBJECT)?
            .to_owned()
            .try_into()
            .map_err(|_| Error::Unauthorized)?;
        Ok((role, id))
    }
}

pub use crate::tsdb::Machine;
impl FromRequestParts<Control> for Machine {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, state: &Control) -> Result<Self> {
        let h = &parts.headers;
        let (role, id) = state.gateway.identity(h)?;
        if !matches!(role, Role::Node | Role::Central) {
            return Err(Error::Forbidden);
        }
        let fp = Fingerprint::try_from(text(h, FINGERPRINT)?.to_owned())
            .map_err(|_| Error::Unauthorized)?;
        match role {
            Role::Node => Ok(Self::Node { id, fp }),
            Role::Central
                if state
                    .gateway
                    .central
                    .as_ref()
                    .is_some_and(|p| p.matches(fp.as_str())) =>
            {
                Ok(Self::Central)
            }
            _ => Err(Error::Forbidden),
        }
    }
}
impl Machine {
    pub fn bind(self, node: &NodeId) -> Result<(Actor, Fingerprint)> {
        match self {
            Self::Node { id, fp } if &id == node => Ok((Actor::new(Role::Node, node), fp)),
            _ => Err(Error::Forbidden),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct Session {
    ca_issuer_enabled: bool,
    subject: NodeId,
    role: Role,
    csrf_token: String,
}
impl FromRequestParts<Control> for Session {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, state: &Control) -> Result<Self> {
        let h = &parts.headers;
        let g = &state.gateway;
        let (role, subject) = g.identity(h)?;
        if !matches!(role, Role::Viewer | Role::Admin) {
            return Err(Error::Forbidden);
        }
        let session = text(h, SESSION)?;
        let mut mac =
            Hmac::<Sha256>::new_from_slice(g.key.0.as_ref()).map_err(|_| Error::Unavailable)?;
        mac.update(format!("csrf/{role}/{}/", subject.as_str()).as_bytes());
        mac.update(session.as_bytes());
        if !matches!(parts.method, Method::GET | Method::HEAD) {
            if role != Role::Admin
                || !single(h, header::ORIGIN).is_some_and(|v| g.origin.accepts(v))
            {
                return Err(Error::Forbidden);
            }
            let mut tag = [0; 32];
            let value = single(h, CSRF).ok_or(Error::Forbidden)?;
            hex::decode_to_slice(value.as_bytes(), &mut tag).map_err(|_| Error::Forbidden)?;
            mac.clone()
                .verify_slice(&tag)
                .map_err(|_| Error::Forbidden)?;
        }
        Ok(Self {
            ca_issuer_enabled: state.issuer.is_some(),
            subject,
            role,
            csrf_token: hex::encode(mac.finalize().into_bytes()),
        })
    }
}
impl Session {
    pub fn actor(&self) -> Actor {
        Actor::new(self.role, &self.subject)
    }
}

pub struct Conditions {
    key: CommandKey,
    expected: Revision,
}
impl FromRequestParts<Control> for Conditions {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, _: &Control) -> Result<Self> {
        let h = &parts.headers;
        let raw = single(h, header::IF_MATCH)
            .ok_or(Error::Precondition)?
            .to_str()
            .map_err(|_| Error::Invalid)?;
        // Our protocol narrows HTTP If-Match to one strong canonical decimal ETag.
        let _: ETag = raw.parse().map_err(|_| Error::Invalid)?;
        let n = raw
            .trim_matches('"')
            .parse::<i64>()
            .map_err(|_| Error::Invalid)?;
        if raw != format!("\"{n}\"") {
            return Err(Error::Invalid);
        }
        let expected = Revision::try_from(n)?;
        let key = text(h, IDEMPOTENCY)
            .map_err(|_| Error::Invalid)?
            .to_owned()
            .try_into()?;
        Ok(Self { key, expected })
    }
}
impl Conditions {
    pub fn require_revision(&self, current: Revision) -> Result<()> {
        if self.expected == current {
            Ok(())
        } else {
            Err(Error::Stale { current })
        }
    }

    pub fn command(self, actor: Actor, id: NodeId, action: Action) -> Command {
        Command {
            actor,
            id,
            action,
            key: self.key,
            expected: self.expected,
        }
    }
}

pub struct Bootstrap(pub Fingerprint);
impl FromRequestParts<Control> for Bootstrap {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, _: &Control) -> Result<Self> {
        let h = &parts.headers;
        single(h, header::AUTHORIZATION).ok_or(Error::Forbidden)?;
        let auth = h
            .typed_get::<Authorization<Bearer>>()
            .ok_or(Error::Forbidden)?;
        // Enforce 32 canonical hex bytes. The protocol hashes the wire representation.
        let _secret = SecretBytes::try_from(auth.token()).map_err(|_| Error::Forbidden)?;
        Ok(Self(Fingerprint::hash(auth.token().as_bytes())))
    }
}

pub struct Payload<T>(pub T);
impl<T: DeserializeOwned + Send> FromRequest<Control> for Payload<T> {
    type Rejection = HttpError;
    async fn from_request(req: Request, state: &Control) -> Result<Self> {
        Json::<T>::from_request(req, state)
            .await
            .map(|Json(v)| Self(v))
            .map_err(|_| Error::Invalid)
    }
}
