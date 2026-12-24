use crate::registry::{Error, Result};
use axum::{
    Router,
    extract::{Path, Request},
    http::{
        HeaderValue,
        header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    },
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};

include!(concat!(env!("OUT_DIR"), "/status_ui.rs"));

const ROOT_PATH: &str = "/status";
const INDEX_PATH: &str = "/status/";
const ASSETS_PATH: &str = "/status/assets/{name}";

#[derive(Clone, Copy)]
struct Asset {
    name: &'static str,
    mime: &'static str,
    data: &'static [u8],
}
impl IntoResponse for Asset {
    fn into_response(self) -> Response {
        let mut response = self.data.into_response();
        response
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static(self.mime));
        response
    }
}
fn asset(name: &str) -> Result<Asset> {
    if ASSETS.is_empty() {
        return Err(Error::Unavailable);
    }
    ASSETS
        .iter()
        .find(|asset| asset.name == name)
        .copied()
        .ok_or(Error::Missing)
}
async fn headers(req: Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    let h = response.headers_mut();
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
    response
}
pub(super) fn routes() -> Router {
    Router::new()
        .route(ROOT_PATH, get(|| async { Redirect::temporary(INDEX_PATH) }))
        .route(INDEX_PATH, get(|| async { asset("") }))
        .route(
            ASSETS_PATH,
            get(|Path(name): Path<String>| async move { asset(&name) }),
        )
        .route_layer(middleware::from_fn(headers))
}
