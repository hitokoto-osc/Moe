use super::{Reply, TypedResponse};
use crate::{
    ledger::{Query, Response, View},
    registry::{Error, now},
};
use axum::{
    Router,
    extract::{Query as Params, State, rejection::QueryRejection},
    routing::get,
};
use std::sync::Arc;

async fn statistic(
    State(view): State<View>,
    params: Result<Params<Query>, QueryRejection>,
) -> Reply<Arc<Response>> {
    let Params(query) = params.map_err(|_| Error::Invalid)?;
    Ok(TypedResponse::ok(view.read(query, now()?).await?))
}
pub(super) fn routes(view: View) -> Router {
    Router::new()
        .route("/v2/statistic", get(statistic))
        .with_state(view)
}
