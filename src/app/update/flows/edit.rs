use iced::{Point, Vector};
use rustman_core::flow::{Flow, GRID, Node, NodeKind};
use rustman_core::store::Change;

use crate::app::AppState;
use crate::app::update::checks::edit_rule;
use crate::message::{AssignmentEdit, FlowEdit, NodeEdit};
use crate::state::flows::{EditKey, NODE_SIZE, NodeChoice, blank_assignment};

/// Between a node and one placed after it.
const GAP: Vector = Vector::new(80.0, 20.0);
const LARGE_NUDGE: f64 = 5.0;

pub(super) fn apply(state: &mut AppState, edit: FlowEdit) {
    match edit {
        FlowEdit::Named(name) => {
            change(state, Some(key("", "flow name")), |flow| flow.name = name);
        }
        FlowEdit::NodeAdded(choice) => add(state, choice),
        FlowEdit::RequestDropped { request_id, at } => drop_request(state, request_id, at),
        FlowEdit::NodeMoved { node, to } => change(state, None, |flow| {
            flow.place(&node, (f64::from(to.x), f64::from(to.y)));
        }),
        FlowEdit::Nudged { right, down, far } => nudge(state, right, down, far),
        FlowEdit::NodeDeleted => {
            if let Some(id) = selected(state) {
                change(state, None, |flow| flow.remove(&id));
            }
        }
        FlowEdit::Connected { from, port, to } => {
            change(state, None, |flow| match &to {
                Some(to) => flow.connect(&from, port, to),
                None => flow.disconnect(&from, port),
            });
        }
        FlowEdit::StartChosen => {
            if let Some(id) = selected(state) {
                change(state, None, |flow| flow.entry = id);
            }
        }
        FlowEdit::Node(edit) => {
            if let Some(id) = selected(state) {
                let key = field_of(&edit).map(|field| key(&id, field));
                change(state, key, |flow| {
                    if let Some(node) = flow.node_mut(&id) {
                        edit_node(node, edit);
                    }
                });
            }
        }
    }
}

pub(super) fn set_script(state: &mut AppState, text: String) {
    let Some(id) = selected(state) else {
        return;
    };
    change(state, Some(key(&id, "script")), |flow| {
        if let Some(NodeKind::Script { source }) = flow.node_mut(&id).map(|node| &mut node.kind) {
            *source = text;
        }
    });
}

fn key(node: &str, field: &'static str) -> EditKey {
    EditKey {
        node: node.to_owned(),
        field,
    }
}

fn selected(state: &AppState) -> Option<String> {
    state.flow_editor.as_ref()?.selected.clone()
}

/// Edits the shown flow and saves it, when it did change.
fn change(state: &mut AppState, key: Option<EditKey>, edit: impl FnOnce(&mut Flow)) {
    let Some(editor) = &mut state.flow_editor else {
        return;
    };
    let Some(flow) = state
        .flows
        .iter_mut()
        .find(|flow| flow.id == editor.flow_id)
    else {
        return;
    };
    let before = flow.clone();
    edit(flow);
    if *flow == before {
        return;
    }
    editor.record(before, key);
    let changed = flow.clone();
    state.write(vec![Change::PutFlow(Box::new(changed))]);
}

/// Adds a node after the selected one, or after the last, and leads the
/// selected one's first free port to it.
fn add(state: &mut AppState, choice: NodeChoice) {
    let Some(flow) = super::shown_flow(state) else {
        return;
    };
    let first_request = state
        .requests
        .get(&flow.collection_id)
        .and_then(|requests| requests.first());
    let (name, request_id) = match (choice, first_request) {
        (NodeChoice::Request, None) => {
            state.status_message =
                Some("This collection has no requests to send. Add one first.".to_owned());
            return;
        }
        (NodeChoice::Request, Some(request)) => (request.name.clone(), request.id.clone()),
        _ => (choice.to_string(), String::new()),
    };
    let selected = selected(state);
    let after = selected
        .as_deref()
        .and_then(|id| flow.node(id))
        .or_else(|| flow.nodes.iter().max_by(|a, b| a.x.total_cmp(&b.x)));
    let at = after.map_or((0.0, 0.0), |node| {
        let right = f64::from(NODE_SIZE.width + GAP.x);
        free_spot(flow, node.x + right, node.y)
    });
    let kind = choice.new_kind(request_id);
    place(state, name, kind, at, selected.as_deref());
}

fn place(state: &mut AppState, name: String, kind: NodeKind, at: (f64, f64), after: Option<&str>) {
    let mut added = None;
    change(state, None, |flow| {
        let id = flow.add(name, kind, at);
        let free = after.and_then(|after| {
            let ports = flow.node(after)?.kind.ports();
            let is_free = |port: &&_| flow.target(after, **port).is_none();
            ports.iter().find(is_free).copied()
        });
        if let Some((after, port)) = after.zip(free) {
            flow.connect(after, port, &id);
        }
        added = Some(id);
    });
    if added.is_some() {
        super::select(state, added);
    }
}

/// The first place at or below a point where a node covers no other.
fn free_spot(flow: &Flow, x: f64, y: f64) -> (f64, f64) {
    let (width, height) = (f64::from(NODE_SIZE.width), f64::from(NODE_SIZE.height));
    let step = height + f64::from(GAP.y);
    let is_free = |y: f64| {
        !flow
            .nodes
            .iter()
            .any(|node| (node.x - x).abs() < width && (node.y - y).abs() < step)
    };
    let mut at = y;
    for _ in 0..=flow.nodes.len() {
        if is_free(at) {
            break;
        }
        at += step;
    }
    (x, at)
}

fn drop_request(state: &mut AppState, request_id: String, at: Point) {
    let Some(flow) = super::shown_flow(state) else {
        return;
    };
    let requests = state.requests.get(&flow.collection_id);
    let name = requests
        .and_then(|requests| requests.iter().find(|request| request.id == request_id))
        .map(|request| request.name.clone());
    let Some(name) = name else {
        state.status_message = Some("A flow sends the requests of its own collection".to_owned());
        return;
    };
    let at = (
        f64::from(at.x - NODE_SIZE.width / 2.0),
        f64::from(at.y - NODE_SIZE.height / 2.0),
    );
    place(state, name, NodeKind::Request { request_id }, at, None);
}

fn nudge(state: &mut AppState, right: i8, down: i8, far: bool) {
    let Some(id) = selected(state) else {
        return;
    };
    let by = if far { GRID * LARGE_NUDGE } else { GRID };
    change(state, Some(key(&id, "place")), |flow| {
        if let Some((x, y)) = flow.node(&id).map(|node| (node.x, node.y)) {
            flow.place(&id, (x + by * f64::from(right), y + by * f64::from(down)));
        }
    });
    let node = super::shown_flow(state).and_then(|flow| flow.node(&id).cloned());
    if let Some((editor, node)) = state.flow_editor.as_mut().zip(node) {
        editor.reveal(&node);
    }
}

/// The text field an edit types into; other edits are undone one by one.
fn field_of(edit: &NodeEdit) -> Option<&'static str> {
    use crate::message::CheckEdit;
    match edit {
        NodeEdit::Named(_) => Some("name"),
        NodeEdit::Delayed(_) => Some("delay"),
        NodeEdit::VariableNamed(_) => Some("variable"),
        NodeEdit::PathChanged(_) => Some("path"),
        NodeEdit::ItemNamed(_) => Some("item"),
        NodeEdit::Check(CheckEdit::Arg(_)) => Some("check argument"),
        NodeEdit::Check(CheckEdit::Expected(_)) => Some("expected"),
        _ => None,
    }
}

fn edit_node(node: &mut Node, edit: NodeEdit) {
    match (&mut node.kind, edit) {
        (_, NodeEdit::Named(name)) => node.name = name,
        (NodeKind::Request { request_id }, NodeEdit::RequestChosen { id, name }) => {
            *request_id = id;
            node.name = name;
        }
        (NodeKind::Condition { check }, NodeEdit::Check(edit)) => edit_rule(check, edit),
        (NodeKind::Delay { ms }, NodeEdit::Delayed(text)) => {
            if text.trim().is_empty() {
                *ms = 0;
            } else if let Ok(typed) = text.trim().parse() {
                *ms = typed;
            }
        }
        (NodeKind::SetVariables { assignments }, edit) => match edit {
            NodeEdit::AssignmentAdded => assignments.push(blank_assignment()),
            NodeEdit::AssignmentRemoved(at) if at < assignments.len() => {
                assignments.remove(at);
            }
            NodeEdit::Assignment(at, edit) => {
                if let Some(assignment) = assignments.get_mut(at) {
                    match edit {
                        AssignmentEdit::Scope(scope) => assignment.scope = scope,
                        AssignmentEdit::Name(name) => assignment.name = name,
                        AssignmentEdit::Value(template) => assignment.template = template,
                    }
                }
            }
            _ => {}
        },
        (NodeKind::ForEach { variable, .. }, NodeEdit::VariableNamed(name)) => *variable = name,
        (NodeKind::ForEach { path, .. }, NodeEdit::PathChanged(text)) => *path = text,
        (NodeKind::ForEach { item_var, .. }, NodeEdit::ItemNamed(name)) => *item_var = name,
        _ => {}
    }
}
