use super::{
    Health, admin,
    auth::Session,
    error::Failure,
    public_v1::{self, Data, Empty, Envelope},
    public_v2,
};
use crate::{
    collector::{
        Aggregate, All, Down, Hitokoto, Memory, Series, ServerStatus, Site, Statistic, Status,
    },
    ledger::{GapReason, Grain, LedgerGap, Point, Response as V2StatisticResponse, model::Scope},
    registry::{Error, Group, Labels, model::*},
    storage::{Gap, Mark},
};
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Moe Admin API",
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
        admin::issue,admin::issue_token,admin::revoke_token,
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
        crate::issuer::IssueRequest,
        crate::issuer::IssuedCertificate,
        Receipt,IssuedToken,
        Node,NodeDetail,EndpointMode,Preflight,
    ))
)]
pub struct AdminApiDoc;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Moe Public API",
        version = env!("CARGO_PKG_VERSION"),
        description = "Read-only public health, live v1 cluster statistics, and backup-confirmed v2 ledger statistics."
    ),
    paths(
        super::healthz,
        public_v1::statistic,
        public_v2::statistic,
    ),
    components(schemas(
        Health,
        Failure,
        Revision,
        NodeId,
        Label,
        Site,
        Scope,
        Grain,
        Empty,
        Memory,
        Hitokoto,
        ServerStatus,
        Status,
        Series,
        All,
        Aggregate,
        Down,
        Statistic,
        Data,
        Envelope<Data>,
        Point,
        GapReason,
        LedgerGap,
        V2StatisticResponse,
    ))
)]
pub struct PublicApiDoc;

pub fn spec() -> Result<String, Error> {
    serde_json::to_string_pretty(&AdminApiDoc::openapi()).map_err(|_| Error::Unavailable)
}

pub fn public_spec() -> Result<String, Error> {
    serde_json::to_string_pretty(&PublicApiDoc::openapi()).map_err(|_| Error::Unavailable)
}
