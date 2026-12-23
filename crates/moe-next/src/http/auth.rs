use super::{Control, error::HttpError};
use crate::registry::{Error, Result, model::*};
use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Request},
    http::{HeaderMap, request::Parts},
};
use hmac::{Hmac, Mac};
use serde::{Serialize, de::DeserializeOwned};
use sha2::Sha256;
use subtle::ConstantTimeEq;

pub struct Gateway {
    pub key: Fingerprint,
    pub origin: String,
    pub central: Option<Fingerprint>,
}
fn header<'a>(h: &'a HeaderMap, k: &str) -> Option<&'a str> {
    let mut values = h.get_all(k).iter();
    let v = values.next()?.to_str().ok()?;
    if v.is_empty() || values.next().is_some() {
        None
    } else {
        Some(v)
    }
}
fn equal(a: &str, b: &str) -> bool {
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}
fn identity<'a>(h: &'a HeaderMap, g: &Gateway) -> Result<(&'a str, NodeId)> {
    if !header(h, "x-moe-gateway-key").is_some_and(|s| equal(s, g.key.as_str())) {
        return Err(Error::Unauthorized);
    }
    let role = header(h, "x-moe-role").ok_or(Error::Unauthorized)?;
    let id = header(h, "x-moe-subject")
        .ok_or(Error::Unauthorized)?
        .to_owned()
        .try_into()
        .map_err(|_| Error::Unauthorized)?;
    Ok((role, id))
}
pub struct Machine {
    pub id: NodeId,
    pub fp: Fingerprint,
    pub central: bool,
}
impl FromRequestParts<Control> for Machine {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, state: &Control) -> Result<Self> {
        let h = &parts.headers;
        let (role, id) = identity(h, &state.gateway)?;
        if !matches!(role, "node" | "central") {
            return Err(Error::Forbidden);
        }
        let fp = Fingerprint::try_from(
            header(h, "x-moe-fingerprint")
                .ok_or(Error::Unauthorized)?
                .to_owned(),
        )?;
        let central = match role {
            "node" => false,
            "central" if state.gateway.central.as_ref() == Some(&fp) => true,
            _ => return Err(Error::Forbidden),
        };
        Ok(Self { id, fp, central })
    }
}
impl Machine {
    pub fn actor(&self, node: &NodeId) -> Result<String> {
        if self.central || &self.id != node {
            return Err(Error::Forbidden);
        }
        Ok(format!("node/{}", node.as_str()))
    }
}
#[derive(Serialize)]
pub struct Session {
    subject: NodeId,
    role: String,
    csrf_token: String,
}
impl FromRequestParts<Control> for Session {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, state: &Control) -> Result<Self> {
        let h = &parts.headers;
        let g = &state.gateway;
        let (role, subject) = identity(h, g)?;
        if !matches!(role, "viewer" | "admin") {
            return Err(Error::Forbidden);
        }
        let session = header(h, "x-moe-session").ok_or(Error::Unauthorized)?;
        let mut mac = Hmac::<Sha256>::new_from_slice(g.key.as_str().as_bytes())
            .map_err(|_| Error::Unavailable)?;
        mac.update(format!("csrf/{role}/{}/{session}", subject.as_str()).as_bytes());
        let csrf_token = hex::encode(mac.finalize().into_bytes());
        if !matches!(
            parts.method,
            axum::http::Method::GET | axum::http::Method::HEAD
        ) && (role != "admin"
            || header(h, "origin") != Some(&g.origin)
            || !header(h, "x-csrf-token").is_some_and(|t| equal(t, &csrf_token)))
        {
            return Err(Error::Forbidden);
        }
        Ok(Self {
            subject,
            role: role.to_owned(),
            csrf_token,
        })
    }
}
impl Session {
    pub fn actor(&self) -> String {
        format!("admin/{}", self.subject.as_str())
    }
}
pub struct Conditions {
    key: String,
    expected: Revision,
}
impl FromRequestParts<Control> for Conditions {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, _: &Control) -> Result<Self> {
        let h = &parts.headers;
        let raw = header(h, "if-match").ok_or(Error::Precondition)?;
        let n = raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or(Error::Invalid)?;
        if !n.bytes().all(|b| b.is_ascii_digit()) || n.len() > 1 && n.starts_with('0') {
            return Err(Error::Invalid);
        }
        let expected = Revision::try_from(n.parse::<i64>().map_err(|_| Error::Invalid)?)?;
        let key = header(h, "idempotency-key").ok_or(Error::Invalid)?;
        if !(8..=96).contains(&key.len())
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            key: key.to_owned(),
            expected,
        })
    }
}
impl Conditions {
    pub fn command(self, actor: String, id: NodeId, action: Action) -> Command {
        Command {
            actor,
            id,
            action,
            key: self.key,
            expected: self.expected,
        }
    }
}
pub fn bootstrap(h: &HeaderMap) -> Result<Fingerprint> {
    let raw = header(h, "authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(Error::Forbidden)?;
    let token = Fingerprint::try_from(raw.to_owned()).map_err(|_| Error::Forbidden)?;
    Ok(Fingerprint::hash(token.as_str().as_bytes()))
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
