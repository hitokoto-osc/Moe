mod admin;
mod auth;
mod error;
mod sd;
mod webui;
use crate::registry::{
    Error, Registry,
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
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone)]
pub struct Control {
    gateway: Arc<Gateway>,
    registry: Registry,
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
async fn placeholder() -> Error {
    Error::Unavailable
}
pub fn public() -> Router {
    Router::new()
        .route(
            "/healthz",
            get(|| async { TypedResponse::ok(Health { status: "ok" }) }),
        )
        .route("/", get(placeholder))
        .route("/v1/statistic", get(placeholder))
        .route("/v1/ping", get(placeholder))
        .route("/v2/statistic", get(placeholder))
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
pub fn control(registry: Registry, gateway: Gateway) -> Router {
    Router::new()
        .nest("/admin/api/v1", admin::routes())
        .merge(sd::routes())
        .merge(webui::routes())
        .layer(DefaultBodyLimit::max(16384))
        .layer(middleware::from_fn(headers))
        .with_state(Control {
            registry,
            gateway: Arc::new(gateway),
        })
}
