use super::{
    Control,
    auth::{Bootstrap, Conditions, Machine, Payload},
    error::{Reply, TypedResponse},
};
use crate::registry::{Group, model::*, targets};
use axum::{
    Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
pub fn routes() -> Router<Control> {
    Router::new()
        .route("/internal/sd/targets", get(discover))
        .route("/internal/registry/register", post(register))
        .route("/internal/registry/heartbeat", post(beat))
}
async fn discover(State(c): State<Control>, machine: Machine) -> Reply<Vec<Group>> {
    let result = match machine {
        Machine::Push { .. } => return Err(crate::registry::Error::Forbidden),
        Machine::Central => targets(&c.registry.list().await?, None),
        Machine::Node { id, fp } => {
            let node = c.registry.edge(&id, &fp).await?;
            targets(&[node], Some(&id))
        }
    };
    Ok(TypedResponse::ok(result))
}
async fn register(
    State(c): State<Control>,
    machine: Machine,
    cond: Conditions,
    Bootstrap(hash): Bootstrap,
    Payload(e): Payload<Enrollment>,
) -> Reply<Receipt> {
    let (actor, fp) = machine.bind(&e.node_id)?;
    let id = e.node_id.clone();
    let action = Action::Create(e, Some(fp), Some(hash));
    Ok(c.commit(cond.command(actor, id, action))
        .await?
        .status(StatusCode::ACCEPTED))
}
async fn beat(
    State(c): State<Control>,
    machine: Machine,
    cond: Conditions,
    Payload(b): Payload<Beat>,
) -> Reply<Receipt> {
    let (actor, fp) = machine.bind(&b.node_id)?;
    c.commit(cond.command(actor, b.node_id.clone(), Action::Heartbeat(b, fp)))
        .await
}
