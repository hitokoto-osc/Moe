use super::{
    Control,
    auth::{Machine, single},
};
use crate::{
    registry::{Error, Result, now},
    tsdb::{ENCODING, MEDIA, VERSION, VERSION_HEADER},
};
use axum::{
    body::to_bytes,
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use tokio::time::{Duration, timeout};
pub(super) struct Accepted;
impl IntoResponse for Accepted {
    fn into_response(self) -> Response {
        StatusCode::NO_CONTENT.into_response()
    }
}
pub(super) async fn write(
    State(state): State<Control>,
    machine: Machine,
    req: Request,
) -> Result<Accepted> {
    if !matches!(machine, Machine::Central) {
        return Err(Error::Forbidden);
    }
    forward(&state.forwarder, &state.registry, machine, req).await
}
pub(super) async fn forward(
    forwarder: &crate::tsdb::Forwarder,
    registry: &crate::registry::Registry,
    machine: Machine,
    req: Request,
) -> Result<Accepted> {
    let _slot = forwarder.reserve()?;
    for (key, value) in [
        (header::CONTENT_TYPE, MEDIA),
        (header::CONTENT_ENCODING, ENCODING),
        (VERSION_HEADER, VERSION),
    ] {
        if !single(req.headers(), key).is_some_and(|v| v == value) {
            return Err(Error::Invalid);
        }
    }
    let bytes = timeout(
        Duration::from_secs(5),
        to_bytes(req.into_body(), 512 * 1024),
    )
    .await
    .map_err(|_| Error::Unavailable)?
    .map_err(|_| Error::Invalid)?;
    forwarder
        .send(machine, registry.inventory()?, bytes, now()?)
        .await?;
    Ok(Accepted)
}
