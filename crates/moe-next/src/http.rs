mod admin;
mod auth;
mod error;
mod ingest;
pub use ingest::router as ingest;
mod openapi;
mod public_v1;
mod public_v2;
mod remote;
mod sd;
mod status_ui;
mod webui;
use crate::registry::{
    Registry,
    model::{Command, Receipt},
};
pub use auth::Gateway;
use axum::{
    Router,
    extract::DefaultBodyLimit,
    extract::Request,
    http::HeaderValue,
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use error::{Reply, TypedResponse};
pub use openapi::{public_spec as public_openapi, spec as openapi};
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

#[derive(Clone)]
pub struct Control {
    issuer: Option<Arc<crate::issuer::Authority>>,
    gateway: Arc<Gateway>,
    registry: Registry,
    forwarder: crate::tsdb::Forwarder,
}
impl Control {
    async fn commit(&self, cmd: Command) -> Reply<Receipt> {
        let r = self.registry.apply(cmd).await?;
        let revision = r.revision;
        Ok(TypedResponse::ok(r).etag(revision))
    }
}
#[derive(Serialize, ToSchema)]
pub(super) struct Health {
    status: &'static str,
}
#[utoipa::path(
    get,
    path = "/healthz",
    operation_id = "getHealthz",
    tag = "public",
    responses(
        (status = 200, description = "Service liveness check", body = Health)
    )
)]
pub(super) async fn healthz() -> TypedResponse<Health> {
    TypedResponse::ok(Health { status: "ok" })
}
pub fn public(view: crate::collector::View, ledger: crate::ledger::View) -> Router {
    public_v1::routes(view)
        .route("/healthz", get(healthz))
        .merge(public_v2::routes(ledger))
        .merge(status_ui::routes())
}
async fn headers(req: Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    let h = response.headers_mut();
    h.insert("cache-control", HeaderValue::from_static("no-store"));
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        "content-security-policy",
        HeaderValue::from_static(webui::CSP),
    );
    response
}
pub fn control(
    registry: Registry,
    gateway: Gateway,
    forwarder: crate::tsdb::Forwarder,
    issuer: Option<crate::issuer::Authority>,
) -> Router {
    Router::new()
        .nest("/admin/api/v1", admin::routes())
        .merge(sd::routes())
        .merge(webui::routes())
        .layer(DefaultBodyLimit::max(16384))
        .route("/internal/write", axum::routing::post(remote::write))
        .layer(middleware::from_fn(headers))
        .with_state(Control {
            issuer: issuer.map(Arc::new),
            registry,
            forwarder,
            gateway: Arc::new(gateway),
        })
}
