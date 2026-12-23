use super::{
    Control,
    auth::{self, Conditions, Machine, Payload},
    error::{Reply, TypedResponse},
};
use crate::registry::{Group, model::*, targets};
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
pub fn routes() -> Router<Control> {
    Router::new()
        .route("/internal/sd/targets", get(discover))
        .route("/internal/registry/register", post(register))
        .route("/internal/registry/heartbeat", post(beat))
}
async fn discover(State(c): State<Control>, machine: Machine) -> Reply<Vec<Group>> {
    let result = if machine.central {
        targets(&c.registry.list().await?, None)
    } else {
        let node = c.registry.edge(&machine.id, &machine.fp).await?;
        targets(&[node], Some(&machine.id))
    };
    Ok(TypedResponse::ok(result))
}
async fn register(
    State(c): State<Control>,
    machine: Machine,
    cond: Conditions,
    h: HeaderMap,
    Payload(e): Payload<Enrollment>,
) -> Reply<Receipt> {
    let actor = machine.actor(&e.node_id)?;
    let action = Action::Create(e, machine.fp, Some(auth::bootstrap(&h)?));
    Ok(c.commit(cond.command(actor, machine.id, action))
        .await?
        .status(StatusCode::ACCEPTED))
}
async fn beat(
    State(c): State<Control>,
    machine: Machine,
    cond: Conditions,
    Payload(b): Payload<Beat>,
) -> Reply<Receipt> {
    let actor = machine.actor(&b.node_id)?;
    c.commit(cond.command(actor, machine.id, Action::Heartbeat(b, machine.fp)))
        .await
}
