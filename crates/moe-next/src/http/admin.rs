use super::{
    Control,
    auth::{Conditions, Payload, Session},
    error::{Reply, TypedResponse},
};
use crate::{
    registry::{Group, model::*, targets},
    storage::{Gap, Mark},
};
use axum::{
    Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;

pub fn routes() -> Router<Control> {
    Router::new()
        .route(
            "/session",
            get(|s: Session| async move { TypedResponse::ok(s) }),
        )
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
}
async fn marks(_: Session, State(c): State<Control>) -> Reply<Vec<Mark>> {
    Ok(TypedResponse::ok(c.registry.watermarks().await?))
}
async fn gaps(_: Session, State(c): State<Control>) -> Reply<Vec<Gap>> {
    Ok(TypedResponse::ok(c.registry.gaps().await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    node_id: Option<NodeId>,
}
async fn preview(
    _: Session,
    State(c): State<Control>,
    Query(view): Query<View>,
) -> Reply<Vec<Group>> {
    Ok(TypedResponse::ok(targets(
        &c.registry.list().await?,
        view.node_id.as_ref(),
    )))
}
async fn nodes(_: Session, State(c): State<Control>) -> Reply<Vec<Node>> {
    Ok(TypedResponse::ok(c.registry.list().await?))
}
async fn node(_: Session, State(c): State<Control>, Path(id): Path<NodeId>) -> Reply<Node> {
    let n = c.registry.node(&id).await?;
    let rev = n.revision;
    Ok(TypedResponse::ok(n).etag(rev))
}
async fn create(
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
async fn grant(
    s: Session,
    State(c): State<Control>,
    cond: Conditions,
    Payload(g): Payload<Grant>,
) -> Reply<Receipt> {
    c.commit(cond.command(s.actor(), g.node_id.clone(), Action::Grant(g)))
        .await
}
macro_rules! endpoint {
    ($name:ident,$payload:ty,$variant:ident) => {
        async fn $name(
            s: Session,
            State(c): State<Control>,
            Path(id): Path<NodeId>,
            cond: Conditions,
            Payload(data): Payload<$payload>,
        ) -> Reply<Receipt> {
            c.commit(cond.command(s.actor(), id, Action::$variant(data)))
                .await
        }
    };
}
endpoint!(edit, Edit, Patch);
endpoint!(remove, Note, Delete);
endpoint!(approve, Approval, Approve);
endpoint!(drain, Note, Drain);
endpoint!(resume, Note, Resume);
endpoint!(retire, Retirement, Retire);
endpoint!(rotate, Rotation, Rotate);
