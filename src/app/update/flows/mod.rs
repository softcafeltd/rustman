//! The flow editor: a collection's flows, edited on a canvas and run.

mod edit;
mod run;

use iced::Task;
use iced::widget::operation::focus;
use rustman_core::flow::{Flow, NodeId, NodeResult, validate};
use rustman_core::store::Change;

use crate::app::AppState;
use crate::message::{FlowMsg, Message, ViewChange};
use crate::state::flows::{FlowEditor, Viewport};

/// Focusing it takes the focus from every field.
pub(crate) const CANVAS_ID: &str = "flow-canvas";
/// The first field of the inspector.
pub(crate) const NODE_NAME_ID: &str = "flow-node-name";

const ZOOM_STEP: f32 = 1.25;

pub(super) fn handle(state: &mut AppState, msg: FlowMsg) -> Task<Message> {
    let Some(editor) = &mut state.flow_editor else {
        return Task::none();
    };
    match msg {
        FlowMsg::Closed => editor.is_open = false,
        FlowMsg::Escaped => {
            if !editor.canvas_focused {
                editor.canvas_focused = true;
                editor.script.lose_focus();
                return focus(CANVAS_ID);
            }
            if editor.selected.take().is_none() {
                editor.is_open = false;
            }
        }
        FlowMsg::CanvasLeft => editor.canvas_focused = false,
        FlowMsg::NodeSelected(id) => {
            editor.canvas_focused = true;
            editor.run.shown = None;
            editor.selected = id;
        }
        FlowMsg::ProblemPressed(id) => {
            editor.canvas_focused = true;
            select(state, id);
        }
        FlowMsg::StepShown(number) => {
            let node = editor.run.step(number).map(|step| step.node.clone());
            select(state, node);
            if let Some(editor) = &mut state.flow_editor {
                editor.run.shown = Some(number);
            }
        }
        FlowMsg::SelectionMoved { backwards } => step_selection(state, backwards),
        FlowMsg::InspectorOpened if editor.selected.is_some() => {
            editor.canvas_focused = false;
            return focus(NODE_NAME_ID);
        }
        FlowMsg::InspectorOpened => {}
        FlowMsg::BodyCopied => {
            let step = editor.selected.as_ref();
            let step = step.and_then(|id| editor.run.step_of(id));
            if let Some(NodeResult::Request(sent)) = step.map(|step| &step.result)
                && let Some(response) = &sent.response
            {
                let body = response.body.clone();
                state.status_message = Some("Copied the body".to_owned());
                return iced::clipboard::write(body);
            }
        }
        FlowMsg::CanvasResized(size) => {
            let is_first = editor.canvas_size.replace(size).is_none();
            if is_first {
                change_view(state, ViewChange::Fitted);
            }
        }
        FlowMsg::View(change) => change_view(state, change),
        FlowMsg::Undone => restore(state, FlowEditor::undone),
        FlowMsg::Redone => restore(state, FlowEditor::redone),
        FlowMsg::Edited(edit) => edit::apply(state, edit),
        FlowMsg::ScriptEdited(action) => {
            let task = editor.script.update(&action);
            script_changed(state);
            return task.map(|m| Message::Flows(FlowMsg::ScriptEdited(m)));
        }
        FlowMsg::Run(msg) => return run::handle(state, msg),
    }
    Task::none()
}

/// Puts the script field's text into the flow, when it is new.
pub(super) fn script_changed(state: &mut AppState) {
    let changed = state
        .flow_editor
        .as_mut()
        .and_then(FlowEditor::changed_script);
    if let Some(source) = changed {
        edit::set_script(state, source);
    }
}

/// Shows flow `id` in place of the request, as it was left when it is the
/// one shown last.
pub(super) fn open(state: &mut AppState, id: String) {
    if !state.flows.iter().any(|flow| flow.id == id) {
        return;
    }
    state.capture.is_open = false;
    let env_id = state.active_env().map(|env| env.id.clone());
    match &mut state.flow_editor {
        Some(editor) if editor.flow_id == id => {
            editor.is_open = true;
            editor.canvas_focused = true;
        }
        editor => *editor = Some(FlowEditor::new(id, env_id)),
    }
}

/// Keeps the editor true to the flow, whatever changed it, its requests or
/// its collection.
pub(super) fn follow(state: &mut AppState) {
    let Some(editor) = &mut state.flow_editor else {
        return;
    };
    let Some(flow) = state.flows.iter().find(|flow| flow.id == editor.flow_id) else {
        state.flow_editor = None;
        return;
    };
    if !editor.is_open {
        return;
    }
    editor.selected = editor.selected.take().filter(|id| flow.node(id).is_some());
    let requests = state.requests.get(&flow.collection_id);
    editor.problems = validate(flow, requests.map_or(&[], Vec::as_slice));
    editor.follow_script(flow);
}

fn shown_flow(state: &AppState) -> Option<&Flow> {
    let id = &state.flow_editor.as_ref()?.flow_id;
    state.flows.iter().find(|flow| &flow.id == id)
}

fn select(state: &mut AppState, id: Option<NodeId>) {
    let node = id
        .as_ref()
        .and_then(|id| shown_flow(state)?.node(id).cloned());
    if let Some(editor) = &mut state.flow_editor {
        editor.run.shown = None;
        if let Some(node) = &node {
            editor.reveal(node);
        }
        editor.selected = node.map(|node| node.id);
    }
}

/// Selects the next node from left to right.
fn step_selection(state: &mut AppState, backwards: bool) {
    let Some(flow) = shown_flow(state) else {
        return;
    };
    let mut nodes: Vec<_> = flow.nodes.iter().collect();
    nodes.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    if nodes.is_empty() {
        return;
    }
    let selected = state
        .flow_editor
        .as_ref()
        .and_then(|editor| editor.selected.as_ref());
    let at = nodes.iter().position(|node| Some(&node.id) == selected);
    let next = match (at, backwards) {
        (None, false) => 0,
        (None, true) => nodes.len() - 1,
        (Some(at), false) => (at + 1) % nodes.len(),
        (Some(at), true) => (at + nodes.len() - 1) % nodes.len(),
    };
    let id = nodes[next].id.clone();
    select(state, Some(id));
}

fn change_view(state: &mut AppState, change: ViewChange) {
    let flow = shown_flow(state).cloned();
    let Some((editor, flow)) = state.flow_editor.as_mut().zip(flow) else {
        return;
    };
    let Some(size) = editor.canvas_size else {
        return;
    };
    let middle = iced::Point::new(size.width / 2.0, size.height / 2.0);
    editor.viewport = match change {
        ViewChange::To(viewport) => viewport,
        ViewChange::ZoomedIn => editor.viewport.zoomed(ZOOM_STEP, middle, size),
        ViewChange::ZoomedOut => editor.viewport.zoomed(ZOOM_STEP.recip(), middle, size),
        ViewChange::Fitted => Viewport::fitting(&flow, size),
    };
}

fn restore(state: &mut AppState, take: fn(&mut FlowEditor, &Flow) -> Option<Flow>) {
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
    if let Some(restored) = take(editor, flow) {
        flow.clone_from(&restored);
        state.write(vec![Change::PutFlow(Box::new(restored))]);
    }
}

#[cfg(test)]
mod tests;
