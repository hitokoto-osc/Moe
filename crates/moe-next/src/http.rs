mod admin;
mod auth;
mod error;
mod openapi;
mod public_v1;
mod public_v2;
mod remote;
mod sd;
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
pub use openapi::spec as openapi;
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone)]
pub struct Control {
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
#[derive(Serialize)]
struct Health {
    status: &'static str,
}
pub fn public(view: crate::collector::View, ledger: crate::ledger::View) -> Router {
    public_v1::routes(view)
        .route(
            "/healthz",
            get(|| async { TypedResponse::ok(Health { status: "ok" }) }),
        )
        .merge(public_v2::routes(ledger))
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
pub fn control(registry: Registry, gateway: Gateway, forwarder: crate::tsdb::Forwarder) -> Router {
    Router::new()
        .nest("/admin/api/v1", admin::routes())
        .merge(sd::routes())
        .merge(webui::routes())
        .layer(DefaultBodyLimit::max(16384))
        .route("/internal/write", axum::routing::post(remote::write))
        .layer(middleware::from_fn(headers))
        .with_state(Control {
            registry,
            forwarder,
            gateway: Arc::new(gateway),
        })
}
