use super::model::*;
use serde::Serialize;
use std::net::SocketAddr;

#[derive(Serialize)]
pub struct Group {
    targets: [SocketAddr; 1],
    labels: Labels,
}
#[derive(Serialize)]
struct Labels {
    __meta_moe_node_id: NodeId,
    __meta_moe_mode: Mode,
}

pub fn targets(nodes: &[Node], edge: Option<&NodeId>) -> Vec<Group> {
    nodes
        .iter()
        .filter(|n| matches!(n.state, Lifecycle::Active | Lifecycle::Draining))
        .filter(|n| match edge {
            Some(id) => n.mode == Mode::EdgePush && &n.node_id == id,
            None => n.mode == Mode::CentralScrape,
        })
        .map(|n| Group {
            targets: [n.target()],
            labels: Labels {
                __meta_moe_node_id: n.node_id.clone(),
                __meta_moe_mode: n.mode,
            },
        })
        .collect()
}
