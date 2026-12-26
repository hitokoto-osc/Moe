//! Dedicated listener. No gateway identity, sessions, admin or service discovery.
use super::{auth::single, headers, remote};
use crate::{
    registry::{Error, Registry, Result, model::*, now},
    tsdb::{Forwarder, Machine},
};
use axum::{
    Router,
    body::to_bytes,
    extract::{FromRequestParts, Request, State},
    http::{HeaderName, header, request::Parts},
    middleware,
    routing::post,
};
use headers::{Authorization, HeaderMapExt, authorization::Bearer};
use std::{sync::Arc, time::Duration};
use tokio::{sync::Semaphore, time::timeout};

const ORIGIN: HeaderName = HeaderName::from_static("x-moe-origin-key");

#[derive(Clone)]
struct Ingest {
    registry: Registry,
    forwarder: Forwarder,
    origin: Option<Fingerprint>,
    slots: Arc<Semaphore>,
}
pub fn router(registry: Registry, forwarder: Forwarder, origin: Option<Fingerprint>) -> Router {
    Router::new()
        .route("/ingest/v1/write", post(write))
        .route("/ingest/v1/snapshot", post(snapshot))
        .layer(middleware::from_fn(headers))
        .with_state(Ingest {
            registry,
            forwarder,
            origin,
            slots: Arc::new(Semaphore::new(16)),
        })
}
struct PushIdentity {
    id: NodeId,
    fp: Fingerprint,
}
impl FromRequestParts<Ingest> for PushIdentity {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, s: &Ingest) -> Result<Self> {
        let h = &parts.headers;
        if let Some(key) = &s.origin {
            let supplied = single(h, ORIGIN).ok_or(Error::Unauthorized)?;
            if !key.matches(Fingerprint::hash(supplied.as_bytes()).as_str()) {
                return Err(Error::Unauthorized);
            }
        }
        single(h, header::AUTHORIZATION).ok_or(Error::Unauthorized)?;
        let auth = h
            .typed_get::<Authorization<Bearer>>()
            .ok_or(Error::Unauthorized)?;
        let (id, fp) = PushToken::identify(auth.token())?;
        s.registry.inventory()?.authorize_push(&id, &fp, now()?)?;
        Ok(Self { id, fp })
    }
}
async fn write(
    State(s): State<Ingest>,
    PushIdentity { id, fp }: PushIdentity,
    req: Request,
) -> Result<remote::Accepted> {
    remote::forward(&s.forwarder, &s.registry, Machine::Push { id, fp }, req).await
}
async fn snapshot(
    State(s): State<Ingest>,
    PushIdentity { id, fp }: PushIdentity,
    req: Request,
) -> Result<remote::Accepted> {
    let _permit = s.slots.try_acquire().map_err(|_| Error::Busy)?;
    let mime = single(req.headers(), header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next());
    if !mime.is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
        || req.headers().contains_key(header::CONTENT_ENCODING)
    {
        return Err(Error::Invalid);
    }
    let bytes = timeout(
        Duration::from_secs(5),
        to_bytes(req.into_body(), 512 * 1024),
    )
    .await
    .map_err(|_| Error::Unavailable)?
    .map_err(|_| Error::Invalid)?;
    let report = crate::collector::Report::decode(&bytes, now()?)?;
    s.registry.push(id, fp, report).await?;
    Ok(remote::Accepted)
}
