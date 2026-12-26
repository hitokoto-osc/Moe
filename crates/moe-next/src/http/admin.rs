use super::{
    Control,
    auth::{Conditions, Payload, Session},
    error::{Failure, Reply, TypedResponse},
};
use crate::{
    issuer::{IssueRequest, IssuedCertificate},
    registry::Error,
    registry::{Group, model::*, targets},
    storage::{Gap, Mark},
};
use axum::{
    Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use utoipa::IntoParams;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/session", get(session_info))
        .route("/targets", get(preview))
        .route("/watermarks", get(marks))
        .route("/gaps", get(gaps))
        .route("/grants", post(grant))
        .route("/nodes", get(nodes).post(create))
        .route("/nodes/{id}", get(node).patch(edit).delete(remove))
        .route("/nodes/{id}/approve", post(approve))
        .route("/nodes/{id}/drain", post(drain))
        .route("/nodes/{id}/resume", post(resume))
        .route("/nodes/{id}/retire", post(retire))
        .route("/nodes/{id}/rotate", post(rotate))
        .route("/nodes/{id}/issue", post(issue))
        .route("/nodes/{id}/issue-token", post(issue_token))
        .route("/nodes/{id}/revoke-token", post(revoke_token))
}

#[utoipa::path(
    get,
    path = "/admin/api/v1/session",
    operation_id = "getSession",
    tag = "admin",
    responses(
        (status = 200, description = "Current authenticated admin session", body = Session),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden", body = Failure),
    )
)]
pub(super) async fn session_info(s: Session) -> TypedResponse<Session> {
    TypedResponse::ok(s)
}

#[utoipa::path(
    get,
    path = "/admin/api/v1/watermarks",
    operation_id = "listWatermarks",
    tag = "admin",
    responses(
        (status = 200, description = "Sealed ledger watermarks", body = [Mark]),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden", body = Failure),
        (status = 503, description = "Registry unavailable", body = Failure),
    )
)]
pub(super) async fn marks(_: Session, State(c): State<Control>) -> Reply<Vec<Mark>> {
    Ok(TypedResponse::ok(c.registry.watermarks().await?))
}

#[utoipa::path(
    get,
    path = "/admin/api/v1/gaps",
    operation_id = "listGaps",
    tag = "admin",
    responses(
        (status = 200, description = "Detected ledger coverage gaps", body = [Gap]),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden", body = Failure),
        (status = 503, description = "Registry unavailable", body = Failure),
    )
)]
pub(super) async fn gaps(_: Session, State(c): State<Control>) -> Reply<Vec<Gap>> {
    Ok(TypedResponse::ok(c.registry.gaps().await?))
}

#[derive(Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub(super) struct View {
    /// Optional edge node ID for peer-filtered HTTP SD view
    #[param(nullable = false)]
    node_id: Option<NodeId>,
}

#[utoipa::path(
    get,
    path = "/admin/api/v1/targets",
    operation_id = "listTargets",
    tag = "admin",
    params(View),
    responses(
        (status = 200, description = "Prometheus HTTP SD target groups", body = [Group]),
        (status = 400, description = "Invalid query parameter", body = Failure),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden", body = Failure),
        (status = 503, description = "Registry unavailable", body = Failure),
    )
)]
pub(super) async fn preview(
    _: Session,
    State(c): State<Control>,
    Query(view): Query<View>,
) -> Reply<Vec<Group>> {
    Ok(TypedResponse::ok(targets(
        &c.registry.list().await?,
        view.node_id.as_ref(),
    )))
}

#[utoipa::path(
    get,
    path = "/admin/api/v1/nodes",
    operation_id = "listNodes",
    tag = "admin",
    responses(
        (status = 200, description = "All registered nodes", body = [NodeDetail]),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden", body = Failure),
        (status = 503, description = "Registry unavailable", body = Failure),
    )
)]
pub(super) async fn nodes(_: Session, State(c): State<Control>) -> Reply<Vec<NodeDetail>> {
    Ok(TypedResponse::ok(
        c.registry
            .list()
            .await?
            .into_iter()
            .map(NodeDetail::from)
            .collect(),
    ))
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct NodePath {
    /// Node identifier
    id: NodeId,
}

#[utoipa::path(
    get,
    path = "/admin/api/v1/nodes/{id}",
    operation_id = "getNode",
    tag = "admin",
    params(NodePath),
    responses(
        (status = 200, description = "Node detail", body = NodeDetail),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden", body = Failure),
        (status = 404, description = "Node not found", body = Failure),
        (status = 503, description = "Registry unavailable", body = Failure),
    )
)]
pub(super) async fn node(
    _: Session,
    State(c): State<Control>,
    Path(path): Path<NodePath>,
) -> Reply<NodeDetail> {
    let n = c.registry.node(&path.id).await?;
    let rev = n.revision;
    Ok(TypedResponse::ok(NodeDetail::from(n)).etag(rev))
}

#[utoipa::path(
    post,
    path = "/admin/api/v1/nodes",
    operation_id = "createNode",
    tag = "admin",
    params(
        ("X-CSRF-Token" = String, Header, description = "CSRF token from current session"),
        ("Idempotency-Key" = CommandKey, Header, description = "Idempotency key for command replay safety"),
        ("If-Match" = String, Header, description = "Optimistic concurrency revision ETag (\"0\" for new node)"),
    ),
    request_body = Manual,
    responses(
        (status = 200, description = "Node creation receipt", body = Receipt),
        (status = 400, description = "Invalid payload", body = Failure),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden or invalid CSRF token", body = Failure),
        (status = 409, description = "Conflict", body = Failure),
        (status = 412, description = "Revision mismatch", body = Failure),
        (status = 428, description = "Missing precondition header", body = Failure),
        (status = 503, description = "Registry unavailable", body = Failure),
    )
)]
pub(super) async fn create(
    s: Session,
    State(c): State<Control>,
    cond: Conditions,
    Payload(m): Payload<Manual>,
) -> Reply<Receipt> {
    c.commit(cond.command(
        s.actor(),
        m.enrollment.node_id.clone(),
        Action::Create(m.enrollment, m.auth_fp, None),
    ))
    .await
}

#[utoipa::path(
    post,
    path = "/admin/api/v1/grants",
    operation_id = "createGrant",
    tag = "admin",
    params(
        ("X-CSRF-Token" = String, Header, description = "CSRF token from current session"),
        ("Idempotency-Key" = CommandKey, Header, description = "Idempotency key for command replay safety"),
        ("If-Match" = String, Header, description = "Optimistic concurrency revision ETag"),
    ),
    request_body = Grant,
    responses(
        (status = 200, description = "Enrollment grant receipt", body = Receipt),
        (status = 400, description = "Invalid payload", body = Failure),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden or invalid CSRF token", body = Failure),
        (status = 409, description = "Conflict", body = Failure),
        (status = 412, description = "Revision mismatch", body = Failure),
        (status = 428, description = "Missing precondition header", body = Failure),
        (status = 503, description = "Registry unavailable", body = Failure),
    )
)]
pub(super) async fn grant(
    s: Session,
    State(c): State<Control>,
    cond: Conditions,
    Payload(g): Payload<Grant>,
) -> Reply<Receipt> {
    c.commit(cond.command(s.actor(), g.node_id.clone(), Action::Grant(g)))
        .await
}

#[utoipa::path(
    post,
    path = "/admin/api/v1/nodes/{id}/issue",
    operation_id = "issueNodeCertificate",
    tag = "admin",
    params(
        NodePath,
        ("X-CSRF-Token" = String, Header, description = "CSRF token from current session"),
        ("Idempotency-Key" = CommandKey, Header, description = "Single-use command key. A replay never returns a private key."),
        ("If-Match" = String, Header, description = "Expected node revision ETag"),
    ),
    request_body = IssueRequest,
    responses(
        (status = 200, description = "New leaf and one-time private key. Never cache or log this response.", body = IssuedCertificate),
        (status = 400, description = "Invalid request or node identity", body = Failure),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden or invalid CSRF token", body = Failure),
        (status = 404, description = "Node not found", body = Failure),
        (status = 409, description = "Retired node or reused command key", body = Failure),
        (status = 412, description = "Stale revision, including a replay after successful issuance", body = Failure),
        (status = 428, description = "Missing precondition header", body = Failure),
        (status = 503, description = "Issuer disabled, validity unavailable or registry unavailable", body = Failure),
    )
)]
pub(super) async fn issue(
    s: Session,
    State(c): State<Control>,
    Path(path): Path<NodePath>,
    cond: Conditions,
    Payload(data): Payload<IssueRequest>,
) -> Reply<IssuedCertificate> {
    let issuer = c.issuer.as_ref().ok_or(Error::Unavailable)?;
    let node = c.registry.node(&path.id).await?;
    cond.require_revision(node.revision)?;
    if node.state == Lifecycle::Retired {
        return Err(Error::Conflict);
    }
    let leaf = issuer.issue(
        &node.node_id,
        *node.endpoint.address().ok_or(Error::Conflict)?.ip(),
        data.validity_days,
    )?;
    // The writer rechecks the revision under lock. A fresh key changes the
    // command digest, so a concurrent duplicate can never replay a receipt.
    let rotation = Rotation {
        reason: data.reason,
        auth_fp: leaf.fingerprint(),
    };
    let receipt = c
        .registry
        .apply(cond.command(s.actor(), path.id, Action::Rotate(rotation)))
        .await?;
    let revision = receipt.revision;
    Ok(TypedResponse::ok(leaf.finish(issuer, receipt)).etag(revision))
}

macro_rules! endpoint {
    ($name:ident, $method:ident, $path:literal, $op:literal, $payload:ty, $variant:ident) => {
        #[utoipa::path(
            $method,
            path = $path,
            operation_id = $op,
            tag = "admin",
            params(
                NodePath,
                ("X-CSRF-Token" = String, Header, description = "CSRF token from current session"),
                ("Idempotency-Key" = CommandKey, Header, description = "Idempotency key for command replay safety"),
                ("If-Match" = String, Header, description = "Expected node revision ETag"),
            ),
            request_body = $payload,
            responses(
                (status = 200, description = "Mutation receipt", body = Receipt),
                (status = 400, description = "Invalid payload", body = Failure),
                (status = 401, description = "Unauthorized", body = Failure),
                (status = 403, description = "Forbidden or invalid CSRF token", body = Failure),
                (status = 404, description = "Node not found", body = Failure),
                (status = 409, description = "Conflict or invalid state transition", body = Failure),
                (status = 412, description = "Revision mismatch", body = Failure),
                (status = 428, description = "Missing precondition header", body = Failure),
                (status = 503, description = "Registry unavailable", body = Failure),
            )
        )]
        pub(super) async fn $name(
            s: Session,
            State(c): State<Control>,
            Path(path): Path<NodePath>,
            cond: Conditions,
            Payload(data): Payload<$payload>,
        ) -> Reply<Receipt> {
            c.commit(cond.command(s.actor(), path.id, Action::$variant(data)))
                .await
        }
    };
}
endpoint!(
    edit,
    patch,
    "/admin/api/v1/nodes/{id}",
    "editNode",
    Edit,
    Patch
);
endpoint!(
    remove,
    delete,
    "/admin/api/v1/nodes/{id}",
    "deleteNode",
    Note,
    Delete
);
endpoint!(
    approve,
    post,
    "/admin/api/v1/nodes/{id}/approve",
    "approveNode",
    Approval,
    Approve
);
endpoint!(
    drain,
    post,
    "/admin/api/v1/nodes/{id}/drain",
    "drainNode",
    Note,
    Drain
);
endpoint!(
    resume,
    post,
    "/admin/api/v1/nodes/{id}/resume",
    "resumeNode",
    Note,
    Resume
);
endpoint!(
    retire,
    post,
    "/admin/api/v1/nodes/{id}/retire",
    "retireNode",
    Retirement,
    Retire
);
endpoint!(
    rotate,
    post,
    "/admin/api/v1/nodes/{id}/rotate",
    "rotateNode",
    Rotation,
    Rotate
);

endpoint!(
    revoke_token,
    post,
    "/admin/api/v1/nodes/{id}/revoke-token",
    "revokeNodeToken",
    Note,
    RevokeToken
);
#[utoipa::path(
    post,
    path = "/admin/api/v1/nodes/{id}/issue-token",
    operation_id = "issueNodeToken",
    tag = "admin",
    params(
        NodePath,
        ("X-CSRF-Token" = String, Header, description = "CSRF token from current session"),
        ("Idempotency-Key" = CommandKey, Header, description = "Single-use command key. A replay never returns a private key."),
        ("If-Match" = String, Header, description = "Expected node revision ETag"),
    ),
    request_body = Note,
    responses(
        (status=200,description="One-time push token and committed revision",body=IssuedToken),
        (status = 400, description = "Invalid request or node identity", body = Failure),
        (status = 401, description = "Unauthorized", body = Failure),
        (status = 403, description = "Forbidden or invalid CSRF token", body = Failure),
        (status = 404, description = "Node not found", body = Failure),
        (status = 409, description = "Retired node or reused command key", body = Failure),
        (status = 412, description = "Stale revision, including a replay after successful issuance", body = Failure),
        (status = 428, description = "Missing precondition header", body = Failure),
        (status = 503, description = "Registry unavailable", body = Failure),
    )
)]
pub(super) async fn issue_token(
    s: Session,
    State(c): State<Control>,
    Path(path): Path<NodePath>,
    cond: Conditions,
    Payload(data): Payload<Note>,
) -> Reply<IssuedToken> {
    let node = c.registry.node(&path.id).await?;
    cond.require_revision(node.revision)?;
    if node.endpoint != EndpointMode::EdgePush || node.state == Lifecycle::Retired {
        return Err(Error::Conflict);
    }
    let (token, auth_fp) = PushToken::issue(&path.id)?;
    let receipt = c
        .registry
        .apply(cond.command(
            s.actor(),
            path.id,
            Action::IssueToken(Rotation {
                reason: data.reason,
                auth_fp,
            }),
        ))
        .await?;
    let revision = receipt.revision;
    Ok(TypedResponse::ok(IssuedToken { receipt, token }).etag(revision))
}
