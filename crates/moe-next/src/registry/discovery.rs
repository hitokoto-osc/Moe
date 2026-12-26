use super::model::*;
use serde::Serialize;
use std::net::SocketAddr;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct Group {
    #[schema(value_type = Vec<String>, min_items = 1, max_items = 1)]
    targets: [SocketAddr; 1],
    labels: Labels,
}
#[derive(Serialize, ToSchema)]
pub struct Labels {
    __meta_moe_node_id: NodeId,
    __meta_moe_mode: Mode,
}

pub fn targets(nodes: &[Node], edge: Option<&NodeId>) -> Vec<Group> {
    nodes
        .iter()
        .filter(|n| matches!(n.state, Lifecycle::Active | Lifecycle::Draining))
        .filter(|n| match edge {
            Some(id) => n.endpoint.mode() == Mode::EdgePush && &n.node_id == id,
            None => n.endpoint.mode() == Mode::CentralScrape,
        })
        .map(|n| Group {
            targets: [n.target()],
            labels: Labels {
                __meta_moe_node_id: n.node_id.clone(),
                __meta_moe_mode: n.endpoint.mode(),
            },
        })
        .collect()
}
