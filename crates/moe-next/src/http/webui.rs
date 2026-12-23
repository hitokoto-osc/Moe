use super::{Control, auth::Session};
use crate::registry::{Error, Result};
use axum::{
    Router,
    extract::Path,
    http::header,
    response::{IntoResponse, Redirect},
    routing::get,
};
include!(concat!(env!("OUT_DIR"), "/ui.rs"));

fn asset(name: &str) -> Result<impl IntoResponse + use<>> {
    if ASSETS.is_empty() {
        return Err(Error::Unavailable);
    }
    let (_, mime, data) = ASSETS
        .iter()
        .find(|(n, _, _)| *n == name)
        .ok_or(Error::Missing)?;
    Ok(([(header::CONTENT_TYPE, *mime)], *data))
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
