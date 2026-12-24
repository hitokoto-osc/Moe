use super::{Reply, TypedResponse, error::Failure};
use crate::{
    ledger::{Grain, Query, Response, View, model::Scope},
    registry::{Error, now},
};
use axum::{
    Router,
    extract::{Query as Params, State, rejection::QueryRejection},
    routing::get,
};
use std::sync::Arc;

#[utoipa::path(
    get,
    path = "/v2/statistic",
    operation_id = "getV2Statistic",
    tag = "public",
    params(
        ("site" = Option<Scope>, Query, description = "Target site scope (defaults to all)"),
        ("from" = Option<i64>, Query, description = "Inclusive start Unix timestamp in whole UTC hours (must pair with to)"),
        ("to" = Option<i64>, Query, description = "Exclusive end Unix timestamp in whole UTC hours (at most 12 calendar months)"),
        ("grain" = Option<Grain>, Query, description = "Aggregation bucket grain (hour, day, or month in Asia/Taipei; at most 744 points)")
    ),
    responses(
        (status = 200, description = "Backup-confirmed permanent total and optional trend buckets", body = Response),
        (status = 400, description = "Invalid query parameters", body = Failure),
        (status = 429, description = "Too many concurrent requests", body = Failure),
        (status = 503, description = "Confirmed ledger publication unavailable", body = Failure),
    )
)]
pub(super) async fn statistic(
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
