mod edit;
mod engine;
#[cfg(test)]
mod tests;
mod validate;

use serde::{Deserialize, Serialize};

use crate::checks::{Check, VariableScope};

pub use edit::GRID;
pub use engine::{
    FlowEnd, FlowEvent, FlowSummary, NodeResult, RequestResult, STEP_CAP, VariableChange, run,
};
pub use validate::{MAX_NODES, Problem, Severity, validate};

pub type NodeId = String;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub collection_id: String,
    pub name: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub entry: NodeId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub name: String,
    #[serde(flatten)]
    pub kind: NodeKind,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeKind {
    Request {
        request_id: String,
    },
    Condition {
        check: Check,
    },
    Delay {
        ms: u64,
    },
    SetVariables {
        assignments: Vec<Assignment>,
    },
    ForEach {
        variable: String,
        path: String,
        item_var: String,
    },
    Script {
        source: String,
    },
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub scope: VariableScope,
    pub name: String,
    pub template: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: NodeId,
    pub port: Port,
    pub to: NodeId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Port {
    Next,
    Ok,
    Fail,
    True,
    False,
    Each,
    Done,
}

impl NodeKind {
    pub fn ports(&self) -> &'static [Port] {
        match self {
            Self::Request { .. } => &[Port::Ok, Port::Fail],
            Self::Condition { .. } => &[Port::True, Port::False],
            Self::ForEach { .. } => &[Port::Each, Port::Done],
            Self::Delay { .. } | Self::SetVariables { .. } | Self::Script { .. } => &[Port::Next],
            Self::Stop => &[],
        }
    }
}

impl Flow {
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    pub fn target(&self, from: &str, port: Port) -> Option<&NodeId> {
        self.edges
            .iter()
            .find(|edge| edge.from == from && edge.port == port)
            .map(|edge| &edge.to)
    }
}
