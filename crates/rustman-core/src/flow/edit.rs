use std::collections::HashMap;

use super::{Edge, Flow, Node, NodeId, NodeKind, Port};

/// Nodes are placed on multiples of this.
pub const GRID: f64 = 20.0;

fn fresh_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn on_grid(at: f64) -> f64 {
    if at.is_finite() {
        (at / GRID).round() * GRID
    } else {
        0.0
    }
}

impl Flow {
    pub fn new(collection_id: String, name: String) -> Self {
        Self {
            id: fresh_id(),
            collection_id,
            name,
            nodes: Vec::new(),
            edges: Vec::new(),
            entry: String::new(),
        }
    }

    /// Adds a node and returns its id. The first one starts the flow.
    pub fn add(&mut self, name: String, kind: NodeKind, (x, y): (f64, f64)) -> NodeId {
        let node = Node {
            id: fresh_id(),
            name,
            kind,
            x: on_grid(x),
            y: on_grid(y),
        };
        let id = node.id.clone();
        self.nodes.push(node);
        if self.node(&self.entry).is_none() {
            self.entry.clone_from(&id);
        }
        id
    }

    pub fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|node| node.id == id)
    }

    pub fn place(&mut self, id: &str, (x, y): (f64, f64)) {
        if let Some(node) = self.node_mut(id) {
            (node.x, node.y) = (on_grid(x), on_grid(y));
        }
    }

    /// Takes a node away with its connections. When it started the flow, the
    /// node it led to does so instead.
    pub fn remove(&mut self, id: &str) {
        if self.entry == id {
            let next = self
                .edges
                .iter()
                .find(|edge| edge.from == id && edge.to != id);
            let next = next.map(|edge| edge.to.clone()).or_else(|| {
                let other = self.nodes.iter().find(|node| node.id != id);
                other.map(|node| node.id.clone())
            });
            self.entry = next.unwrap_or_default();
        }
        self.nodes.retain(|node| node.id != id);
        self.edges.retain(|edge| edge.from != id && edge.to != id);
    }

    /// Leads a port of `from` to `to`, and nowhere else.
    pub fn connect(&mut self, from: &str, port: Port, to: &str) {
        let has_port = self
            .node(from)
            .is_some_and(|node| node.kind.ports().contains(&port));
        if !has_port || self.node(to).is_none() {
            return;
        }
        self.disconnect(from, port);
        self.edges.push(Edge {
            from: from.to_owned(),
            port,
            to: to.to_owned(),
        });
    }

    pub fn disconnect(&mut self, from: &str, port: Port) {
        self.edges
            .retain(|edge| edge.from != from || edge.port != port);
    }

    /// A copy under a fresh id for `collection_id`, sending the requests
    /// `renamed` maps the original's to.
    pub fn copied_to(&self, collection_id: &str, renamed: &HashMap<String, String>) -> Self {
        let mut copy = Self {
            id: fresh_id(),
            collection_id: collection_id.to_owned(),
            ..self.clone()
        };
        for node in &mut copy.nodes {
            if let NodeKind::Request { request_id } = &mut node.kind
                && let Some(new) = renamed.get(request_id)
            {
                request_id.clone_from(new);
            }
        }
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn delay() -> NodeKind {
        NodeKind::Delay { ms: 1 }
    }

    #[test]
    fn nodes_are_added_on_the_grid_and_the_first_starts_the_flow() {
        let mut flow = Flow::new("c".into(), "f".into());
        let first = flow.add("a".into(), delay(), (29.0, -31.0));
        let second = flow.add("b".into(), delay(), (f64::NAN, 0.0));
        assert_eq!(flow.entry, first);
        let at = |flow: &Flow, id: &str| flow.node(id).map(|node| (node.x, node.y));
        assert_eq!(at(&flow, &first), Some((20.0, -40.0)));
        assert_eq!(at(&flow, &second), Some((0.0, 0.0)));
        flow.place(&second, (11.0, 9.0));
        assert_eq!(at(&flow, &second), Some((20.0, 0.0)));
    }

    #[test]
    fn a_port_leads_to_one_node() {
        let mut flow = Flow::new("c".into(), "f".into());
        let ids: Vec<_> = (0..3)
            .map(|n| flow.add(n.to_string(), delay(), (0.0, 0.0)))
            .collect();
        flow.connect(&ids[0], Port::Next, &ids[1]);
        flow.connect(&ids[0], Port::Next, &ids[2]);
        flow.connect(&ids[0], Port::Ok, &ids[1]);
        flow.connect(&ids[1], Port::Next, "gone");
        assert_eq!(flow.edges.len(), 1);
        assert_eq!(flow.target(&ids[0], Port::Next), Some(&ids[2]));
        flow.disconnect(&ids[0], Port::Next);
        assert!(flow.edges.is_empty());
    }

    #[test]
    fn a_removed_node_takes_its_connections_and_hands_the_start_on() {
        let mut flow = Flow::new("c".into(), "f".into());
        let ids: Vec<_> = (0..3)
            .map(|n| flow.add(n.to_string(), delay(), (0.0, 0.0)))
            .collect();
        flow.connect(&ids[0], Port::Next, &ids[2]);
        flow.connect(&ids[2], Port::Next, &ids[1]);
        flow.remove(&ids[0]);
        assert_eq!(
            (flow.entry.as_str(), flow.edges.len()),
            (ids[2].as_str(), 1)
        );
        flow.remove(&ids[2]);
        assert_eq!(
            (flow.entry.as_str(), flow.edges.len()),
            (ids[1].as_str(), 0)
        );
        flow.remove(&ids[1]);
        assert_eq!(flow.entry, "");
    }

    #[test]
    fn a_copy_sends_the_copied_requests() {
        let mut flow = Flow::new("c".into(), "f".into());
        let send = |id: &str| NodeKind::Request {
            request_id: id.into(),
        };
        flow.add("a".into(), send("old"), (0.0, 0.0));
        flow.add("b".into(), send("other"), (0.0, 0.0));
        let copy = flow.copied_to("d", &HashMap::from([("old".to_owned(), "new".to_owned())]));
        assert_ne!(copy.id, flow.id);
        assert_eq!(copy.collection_id, "d");
        assert_eq!(copy.nodes[0].kind, send("new"));
        assert_eq!(copy.nodes[1].kind, send("other"));
        assert_eq!(copy.entry, flow.entry);
    }
}
