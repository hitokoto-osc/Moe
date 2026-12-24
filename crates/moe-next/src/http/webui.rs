use super::{Control, auth::Session};
use crate::registry::{Error, Result};
use axum::{
    Router,
    extract::Path,
    http::{HeaderValue, header},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
include!(concat!(env!("OUT_DIR"), "/ui.rs"));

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
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(self.mime));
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
pub fn routes() -> Router<Control> {
    Router::new()
        .route(
            "/admin/ui",
            get(|_: Session| async { Redirect::temporary("/admin/ui/") }),
        )
        .route("/admin/ui/", get(|_: Session| async { asset("") }))
        .route(
            "/admin/ui/assets/{name}",
            get(|_: Session, Path(name): Path<String>| async move { asset(&name) }),
        )
}
