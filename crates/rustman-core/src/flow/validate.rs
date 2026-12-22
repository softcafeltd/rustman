use std::collections::{HashMap, HashSet};

use super::{Flow, NodeId, NodeKind, Port};
use crate::domain::collection::SavedRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub node: Option<NodeId>,
    pub severity: Severity,
    pub message: String,
}

impl Problem {
    fn error(node: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            node: node.map(str::to_owned),
            severity: Severity::Error,
            message: message.into(),
        }
    }

    fn warning(node: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            node: node.map(str::to_owned),
            severity: Severity::Warning,
            message: message.into(),
        }
    }
}

pub const MAX_NODES: usize = 500;

pub fn validate(flow: &Flow, requests: &[SavedRequest]) -> Vec<Problem> {
    let mut problems = Vec::new();
    if flow.nodes.len() > MAX_NODES {
        problems.push(Problem::error(
            None,
            format!("A flow holds at most {MAX_NODES} nodes"),
        ));
        return problems;
    }
    let mut ids = HashSet::new();
    for node in &flow.nodes {
        if !ids.insert(node.id.as_str()) {
            problems.push(Problem::error(Some(&node.id), "Two nodes share this id"));
        }
        if let NodeKind::Request { request_id } = &node.kind
            && !requests.iter().any(|request| &request.id == request_id)
        {
            problems.push(Problem::error(
                Some(&node.id),
                "The request this node sends no longer exists",
            ));
        }
        if let NodeKind::SetVariables { assignments } = &node.kind
            && assignments.iter().any(|set| set.name.trim().is_empty())
        {
            problems.push(Problem::error(
                Some(&node.id),
                "A variable to set has no name",
            ));
        }
        if let NodeKind::ForEach {
            variable,
            path,
            item_var,
        } = &node.kind
        {
            if variable.trim().is_empty() || item_var.trim().is_empty() {
                problems.push(Problem::error(
                    Some(&node.id),
                    "A for-each needs a source variable and an item variable",
                ));
            }
            if crate::json_path::JsonPath::parse(path).is_err() {
                problems.push(Problem::error(Some(&node.id), "The JSONPath is not valid"));
            }
        }
    }
    if !ids.contains(flow.entry.as_str()) {
        problems.push(Problem::error(None, "The flow has no start node"));
    }
    let mut used_ports: HashSet<(&str, Port)> = HashSet::new();
    for edge in &flow.edges {
        let Some(from) = flow.node(&edge.from) else {
            problems.push(Problem::error(
                None,
                "A connection starts at a missing node",
            ));
            continue;
        };
        if flow.node(&edge.to).is_none() {
            problems.push(Problem::error(
                Some(&edge.from),
                "A connection ends at a missing node",
            ));
        }
        if !from.kind.ports().contains(&edge.port) {
            problems.push(Problem::error(
                Some(&edge.from),
                "A connection leaves a port this node does not have",
            ));
        }
        if !used_ports.insert((edge.from.as_str(), edge.port)) {
            problems.push(Problem::error(
                Some(&edge.from),
                "A port has more than one connection",
            ));
        }
    }
    problems.extend(unreachable(flow));
    problems.extend(cycles(flow));
    problems
}

fn successors<'a>(flow: &'a Flow, node: &str, through_for_each: bool) -> Vec<&'a str> {
    let is_for_each = flow
        .node(node)
        .is_some_and(|n| matches!(n.kind, NodeKind::ForEach { .. }));
    if is_for_each && !through_for_each {
        return Vec::new();
    }
    flow.edges
        .iter()
        .filter(|edge| edge.from == node)
        .map(|edge| edge.to.as_str())
        .collect()
}

fn unreachable(flow: &Flow) -> Vec<Problem> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack = vec![flow.entry.as_str()];
    while let Some(current) = stack.pop() {
        if seen.insert(current) {
            stack.extend(successors(flow, current, true));
        }
    }
    flow.nodes
        .iter()
        .filter(|node| !seen.contains(node.id.as_str()))
        .map(|node| Problem::warning(Some(&node.id), "Nothing leads to this node"))
        .collect()
}

fn cycles(flow: &Flow) -> Vec<Problem> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Visiting,
        Done,
    }
    fn visit<'a>(
        flow: &'a Flow,
        node: &'a str,
        marks: &mut HashMap<&'a str, Mark>,
        found: &mut Vec<String>,
    ) {
        match marks.get(node) {
            Some(Mark::Done) => return,
            Some(Mark::Visiting) => {
                found.push(node.to_owned());
                return;
            }
            None => {}
        }
        marks.insert(node, Mark::Visiting);
        for next in successors(flow, node, false) {
            visit(flow, next, marks, found);
        }
        marks.insert(node, Mark::Done);
    }
    let mut marks = HashMap::new();
    let mut found = Vec::new();
    for node in &flow.nodes {
        visit(flow, &node.id, &mut marks, &mut found);
    }
    found.sort();
    found.dedup();
    found
        .into_iter()
        .map(|node| {
            Problem::error(
                Some(&node),
                "This node is part of a loop that does not go through a for-each",
            )
        })
        .collect()
}
