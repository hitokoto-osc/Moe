use super::{admin, auth::Session, error::Failure};
use crate::{
    registry::{Error, Group, Labels, model::*},
    storage::{Gap, Mark},
};
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Moe Next Admin API",
        version = env!("CARGO_PKG_VERSION"),
        description = "Control-plane registry, HTTP SD preview, and ledger inspection API."
    ),
    paths(
        admin::session_info,
        admin::marks,
        admin::gaps,
        admin::preview,
        admin::nodes,
        admin::node,
        admin::create,
        admin::grant,
        admin::edit,
        admin::remove,
        admin::approve,
        admin::drain,
        admin::resume,
        admin::retire,
        admin::rotate,
    ),
    components(schemas(
        Session,
        Failure,
        Group,
        Labels,
        Mark,
        Gap,
        NodeId,
        Instance,
        Fingerprint,
        CommandKey,
        Label,
        Reason,
        Revision,
        Mode,
        Lifecycle,
        entity::PollError,
        Role,
        Enrollment,
        Manual,
        Grant,
        Edit,
        Note,
        Approval,
        Retirement,
        Rotation,
        Receipt,
        Node,
    ))
)]
pub struct AdminApiDoc;

pub fn spec() -> Result<String, Error> {
    serde_json::to_string_pretty(&AdminApiDoc::openapi()).map_err(|_| Error::Unavailable)
}
