//! The flow editor: where the canvas looks, what is selected, the edits that
//! can be undone, and how the last run went.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use iced::{Point, Rectangle, Size};
use iced_code_editor::CodeEditor;
use rustman_core::checks::{Check, Op, Subject, VariableScope};
use rustman_core::flow::{
    Assignment, Flow, FlowSummary, Node, NodeId, NodeKind, NodeResult, Port, Problem, Severity,
    VariableChange,
};
use tokio_util::sync::DropGuard;

use crate::state::tabs::make_code_editor;

pub const NODE_SIZE: Size = Size::new(200.0, 60.0);

const UNDO_KEPT: usize = 100;
/// Steps of a run kept to look back at; older ones only leave their
/// variables behind.
const STEPS_KEPT: usize = 300;
const ZOOM_RANGE: (f32, f32) = (0.25, 2.0);
/// Kept free around a node brought into view.
const VIEW_MARGIN: f32 = 40.0;

pub fn node_bounds(node: &Node) -> Rectangle {
    Rectangle::new(Point::new(node.x as f32, node.y as f32), NODE_SIZE)
}

/// The part of the flow the canvas shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// The point of the flow in the middle of the canvas.
    pub center: Point,
    pub zoom: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            center: Point::ORIGIN,
            zoom: 1.0,
        }
    }
}

impl Viewport {
    pub fn to_screen(self, at: Point, canvas: Size) -> Point {
        Point::new(
            (at.x - self.center.x) * self.zoom + canvas.width / 2.0,
            (at.y - self.center.y) * self.zoom + canvas.height / 2.0,
        )
    }

    pub fn to_flow(self, at: Point, canvas: Size) -> Point {
        Point::new(
            (at.x - canvas.width / 2.0) / self.zoom + self.center.x,
            (at.y - canvas.height / 2.0) / self.zoom + self.center.y,
        )
    }

    /// Moves what is shown by a distance on the screen.
    pub fn panned(self, by: iced::Vector) -> Self {
        Self {
            center: Point::new(
                self.center.x - by.x / self.zoom,
                self.center.y - by.y / self.zoom,
            ),
            ..self
        }
    }

    /// Zooms with the point under `at` staying where it is.
    pub fn zoomed(self, factor: f32, at: Point, canvas: Size) -> Self {
        let held = self.to_flow(at, canvas);
        let zoom = (self.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        Self {
            center: Point::new(
                held.x - (at.x - canvas.width / 2.0) / zoom,
                held.y - (at.y - canvas.height / 2.0) / zoom,
            ),
            zoom,
        }
    }

    /// Shows all of `flow`, no larger than its real size.
    pub fn fitting(flow: &Flow, canvas: Size) -> Self {
        let Some(all) = flow
            .nodes
            .iter()
            .map(node_bounds)
            .reduce(|all, bounds| all.union(&bounds))
        else {
            return Self::default();
        };
        let zoom = (canvas.width / (all.width + 2.0 * VIEW_MARGIN))
            .min(canvas.height / (all.height + 2.0 * VIEW_MARGIN))
            .clamp(ZOOM_RANGE.0, 1.0);
        Self {
            center: all.center(),
            zoom,
        }
    }

    /// Moves just enough to show `bounds` whole.
    pub fn revealing(self, bounds: Rectangle, canvas: Size) -> Self {
        let half = Size::new(
            (canvas.width / 2.0 / self.zoom - VIEW_MARGIN).max(bounds.width / 2.0),
            (canvas.height / 2.0 / self.zoom - VIEW_MARGIN).max(bounds.height / 2.0),
        );
        Self {
            center: Point::new(
                self.center
                    .x
                    .max(bounds.x + bounds.width - half.width)
                    .min(bounds.x + half.width),
                self.center
                    .y
                    .max(bounds.y + bounds.height - half.height)
                    .min(bounds.y + half.height),
            ),
            ..self
        }
    }
}

/// The kinds of node the editor adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeChoice {
    Request,
    Condition,
    Delay,
    SetVariables,
    ForEach,
    Script,
    Stop,
}

impl NodeChoice {
    pub const ALL: [Self; 7] = [
        Self::Request,
        Self::Condition,
        Self::Delay,
        Self::SetVariables,
        Self::ForEach,
        Self::Script,
        Self::Stop,
    ];

    pub fn of(kind: &NodeKind) -> Self {
        match kind {
            NodeKind::Request { .. } => Self::Request,
            NodeKind::Condition { .. } => Self::Condition,
            NodeKind::Delay { .. } => Self::Delay,
            NodeKind::SetVariables { .. } => Self::SetVariables,
            NodeKind::ForEach { .. } => Self::ForEach,
            NodeKind::Script { .. } => Self::Script,
            NodeKind::Stop => Self::Stop,
        }
    }

    /// A new node's settings; `request_id` is the request it sends if it is
    /// one that does.
    pub fn new_kind(self, request_id: String) -> NodeKind {
        match self {
            Self::Request => NodeKind::Request { request_id },
            Self::Condition => NodeKind::Condition {
                check: Check::new(Subject::Status, Op::Equals, "200"),
            },
            Self::Delay => NodeKind::Delay { ms: 1000 },
            Self::SetVariables => NodeKind::SetVariables {
                assignments: vec![blank_assignment()],
            },
            Self::ForEach => NodeKind::ForEach {
                variable: String::new(),
                path: "$".to_owned(),
                item_var: "item".to_owned(),
            },
            Self::Script => NodeKind::Script {
                source: String::new(),
            },
            Self::Stop => NodeKind::Stop,
        }
    }
}

impl std::fmt::Display for NodeChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Request => "Request",
            Self::Condition => "Condition",
            Self::Delay => "Delay",
            Self::SetVariables => "Set variables",
            Self::ForEach => "For each",
            Self::Script => "Script",
            Self::Stop => "Stop",
        })
    }
}

pub fn blank_assignment() -> Assignment {
    Assignment {
        scope: VariableScope::Environment,
        name: String::new(),
        template: String::new(),
    }
}

pub fn port_label(port: Port) -> &'static str {
    match port {
        Port::Next => "next",
        Port::Ok => "ok",
        Port::Fail => "fail",
        Port::True => "true",
        Port::False => "false",
        Port::Each => "each",
        Port::Done => "done",
    }
}

/// What a run of edits changes, so typing a word is one step to undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditKey {
    pub node: NodeId,
    pub field: &'static str,
}

/// One node a run went through.
#[derive(Debug, Clone)]
pub struct Step {
    pub node: NodeId,
    pub result: NodeResult,
    pub port: Option<Port>,
    pub changed: Vec<VariableChange>,
    pub body_cut: bool,
}

impl Step {
    pub fn failed(&self) -> bool {
        self.port == Some(Port::Fail) || matches!(self.result, NodeResult::Failed(_))
    }
}

/// What the run in the background reports.
#[derive(Debug, Clone)]
pub enum RunEvent {
    Started(NodeId),
    Finished(Box<Step>),
    Ended(FlowSummary),
}

type VariableId = (usize, String);

/// A variable as it was after a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownVariable<'a> {
    pub change: &'a VariableChange,
    /// The step looked at is the one that set it.
    pub is_new: bool,
}

#[derive(Debug, Default)]
pub struct FlowRun {
    /// Tells this run's events from those of one before it.
    pub generation: u64,
    /// Stops the run when it is dropped.
    pub cancel: Option<DropGuard>,
    pub current: Option<NodeId>,
    pub steps: VecDeque<Step>,
    /// Steps let go to keep [`STEPS_KEPT`].
    pub dropped: usize,
    /// The step looked at, by its number in the run.
    pub shown: Option<usize>,
    pub summary: Option<FlowSummary>,
    pub stopped: bool,
    /// Whether each node failed the last time it ran.
    pub failed: HashMap<NodeId, bool>,
    pub taken: HashSet<(NodeId, Port)>,
    settled: BTreeMap<VariableId, VariableChange>,
}

fn variable_id(change: &VariableChange) -> VariableId {
    let scope = VariableScope::ALL
        .iter()
        .position(|scope| *scope == change.scope);
    (scope.unwrap_or_default(), change.name.clone())
}

impl FlowRun {
    pub fn started(generation: u64, cancel: DropGuard) -> Self {
        Self {
            generation,
            cancel: Some(cancel),
            ..Self::default()
        }
    }

    pub fn is_running(&self) -> bool {
        self.cancel.is_some()
    }

    pub fn has_run(&self) -> bool {
        self.is_running() || self.stopped || self.summary.is_some()
    }

    pub fn apply(&mut self, event: RunEvent) {
        match event {
            RunEvent::Started(node) => self.current = Some(node),
            RunEvent::Finished(step) => {
                self.current = None;
                self.failed.insert(step.node.clone(), step.failed());
                if let Some(port) = step.port {
                    self.taken.insert((step.node.clone(), port));
                }
                self.steps.push_back(*step);
                if self.steps.len() > STEPS_KEPT
                    && let Some(oldest) = self.steps.pop_front()
                {
                    for change in oldest.changed {
                        self.settled.insert(variable_id(&change), change);
                    }
                    self.shown = self.shown.filter(|shown| *shown > self.dropped);
                    self.dropped += 1;
                }
            }
            RunEvent::Ended(summary) => {
                self.current = None;
                self.summary = Some(summary);
            }
        }
    }

    pub fn step(&self, number: usize) -> Option<&Step> {
        self.steps.get(number.checked_sub(self.dropped)?)
    }

    /// The step looked at, or the last one of `node`.
    pub fn step_of(&self, node: &str) -> Option<&Step> {
        self.shown
            .and_then(|number| self.step(number))
            .filter(|step| step.node == node)
            .or_else(|| self.steps.iter().rev().find(|step| step.node == node))
    }

    /// The variables the run had changed after the step looked at, or by now.
    pub fn variables(&self) -> Vec<ShownVariable<'_>> {
        let last = (self.dropped + self.steps.len()).checked_sub(1);
        let shown = self.shown.or(last);
        let mut seen: BTreeMap<VariableId, ShownVariable<'_>> = self
            .settled
            .iter()
            .map(|(id, change)| {
                let is_new = false;
                (id.clone(), ShownVariable { change, is_new })
            })
            .collect();
        for (offset, step) in self.steps.iter().enumerate() {
            let number = self.dropped + offset;
            if shown.is_some_and(|shown| number > shown) {
                break;
            }
            let is_new = shown == Some(number);
            for change in &step.changed {
                seen.insert(variable_id(change), ShownVariable { change, is_new });
            }
        }
        seen.into_values().collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowRunOptions {
    /// The environment the run uses; `None` runs without one.
    pub env_id: Option<String>,
    pub acknowledged_env: Option<String>,
    pub keep_changes: bool,
}

pub struct FlowEditor {
    pub flow_id: String,
    /// Shown in place of the open request. Hidden, it keeps its run.
    pub is_open: bool,
    pub selected: Option<NodeId>,
    /// Keys act on the canvas and not on a field.
    pub canvas_focused: bool,
    pub viewport: Viewport,
    /// Known once the canvas was drawn.
    pub canvas_size: Option<Size>,
    pub problems: Vec<Problem>,
    /// The selected script node's source.
    pub script: CodeEditor,
    script_source: String,
    pub options: FlowRunOptions,
    pub run: FlowRun,
    undo: Vec<Flow>,
    redo: Vec<Flow>,
    last_edit: Option<EditKey>,
}

impl FlowEditor {
    pub fn new(flow_id: String, env_id: Option<String>) -> Self {
        Self {
            flow_id,
            is_open: true,
            selected: None,
            canvas_focused: true,
            viewport: Viewport::default(),
            canvas_size: None,
            problems: Vec::new(),
            script: make_code_editor("", "js"),
            script_source: String::new(),
            options: FlowRunOptions {
                env_id,
                acknowledged_env: None,
                keep_changes: true,
            },
            run: FlowRun::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
        }
    }

    pub fn has_errors(&self) -> bool {
        self.problems
            .iter()
            .any(|problem| problem.severity == Severity::Error)
    }

    /// Notes the flow as it was before an edit. Edits with the same key in a
    /// row are undone together.
    pub fn record(&mut self, before: Flow, key: Option<EditKey>) {
        self.redo.clear();
        if key.is_some() && key == self.last_edit {
            return;
        }
        self.last_edit = key;
        self.undo.push(before);
        if self.undo.len() > UNDO_KEPT {
            self.undo.remove(0);
        }
    }

    pub fn undone(&mut self, now: &Flow) -> Option<Flow> {
        self.last_edit = None;
        let before = self.undo.pop()?;
        self.redo.push(now.clone());
        Some(before)
    }

    pub fn redone(&mut self, now: &Flow) -> Option<Flow> {
        self.last_edit = None;
        let after = self.redo.pop()?;
        self.undo.push(now.clone());
        Some(after)
    }

    /// The script the field holds, when it is not the one last read.
    pub fn changed_script(&mut self) -> Option<String> {
        let source = self.script.content();
        (source != self.script_source).then(|| {
            self.script_source.clone_from(&source);
            source
        })
    }

    /// Shows the selected node's script, unless the field already does.
    pub fn follow_script(&mut self, flow: &Flow) {
        let node = self.selected.as_ref().and_then(|id| flow.node(id));
        let Some(NodeKind::Script { source }) = node.map(|node| &node.kind) else {
            return;
        };
        if *source != self.script_source {
            self.script = make_code_editor(source, "js");
            self.script_source.clone_from(source);
        }
    }

    pub fn reveal(&mut self, node: &Node) {
        if let Some(size) = self.canvas_size {
            self.viewport = self.viewport.revealing(node_bounds(node), size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: Size = Size::new(800.0, 600.0);

    #[test]
    fn a_point_goes_to_the_screen_and_back() {
        let view = Viewport {
            center: Point::new(120.0, -40.0),
            zoom: 0.5,
        };
        let at = Point::new(33.0, 71.0);
        let back = view.to_flow(view.to_screen(at, CANVAS), CANVAS);
        assert!(back.distance(at) < 0.01);
    }

    #[test]
    fn zooming_holds_the_point_under_the_pointer() {
        let view = Viewport::default();
        let pointer = Point::new(100.0, 500.0);
        let held = view.to_flow(pointer, CANVAS);
        let zoomed = view.zoomed(1.5, pointer, CANVAS);
        assert!(zoomed.to_flow(pointer, CANVAS).distance(held) < 0.01);
        assert!((view.zoomed(100.0, pointer, CANVAS).zoom - ZOOM_RANGE.1).abs() < 0.01);
    }

    #[test]
    fn revealing_moves_only_as_far_as_needed() {
        let view = Viewport::default();
        let near = Rectangle::new(Point::new(-50.0, -20.0), NODE_SIZE);
        assert_eq!(view.revealing(near, CANVAS), view);
        let right = Rectangle::new(Point::new(500.0, 0.0), NODE_SIZE);
        let moved = view.revealing(right, CANVAS);
        let edge = moved.to_screen(Point::new(700.0, 0.0), CANVAS);
        assert!((edge.x - (CANVAS.width - VIEW_MARGIN)).abs() < 0.01);
        assert!((moved.center.y).abs() < 0.01);
    }

    fn step(node: &str, name: &str, value: &str) -> RunEvent {
        RunEvent::Finished(Box::new(Step {
            node: node.into(),
            result: NodeResult::Variables,
            port: Some(Port::Next),
            changed: vec![VariableChange {
                scope: VariableScope::Environment,
                name: name.into(),
                value: Some(value.into()),
                secret: false,
            }],
            body_cut: false,
        }))
    }

    fn shown(run: &FlowRun) -> Vec<(&str, &str, bool)> {
        run.variables()
            .iter()
            .map(|variable| {
                let change = variable.change;
                let value = change.value.as_deref().unwrap_or_default();
                (change.name.as_str(), value, variable.is_new)
            })
            .collect()
    }

    #[test]
    fn the_variables_are_those_after_the_step_looked_at() {
        let mut run = FlowRun::default();
        run.apply(step("a", "x", "1"));
        run.apply(step("b", "y", "2"));
        run.apply(step("a", "x", "3"));
        assert_eq!(shown(&run), [("x", "3", true), ("y", "2", false)]);
        run.shown = Some(1);
        assert_eq!(shown(&run), [("x", "1", false), ("y", "2", true)]);
    }

    #[test]
    fn a_long_run_lets_old_steps_go_and_keeps_their_variables() {
        let mut run = FlowRun::default();
        run.apply(step("a", "first", "1"));
        run.shown = Some(0);
        for n in 0..STEPS_KEPT {
            run.apply(step("b", "n", &n.to_string()));
        }
        assert_eq!((run.dropped, run.steps.len()), (1, STEPS_KEPT));
        assert_eq!(run.shown, None, "the step looked at is gone");
        let last = (STEPS_KEPT - 1).to_string();
        assert_eq!(
            shown(&run),
            [("first", "1", false), ("n", last.as_str(), true)]
        );
        assert!(run.step(0).is_none());
        assert!(run.step(STEPS_KEPT).is_some());
    }

    #[test]
    fn typing_is_one_step_to_undo() {
        let mut editor = FlowEditor::new("f".into(), None);
        let named = |name: &str| Flow {
            name: name.into(),
            ..Flow::new("c".into(), String::new())
        };
        let key = |field| {
            Some(EditKey {
                node: "n".into(),
                field,
            })
        };
        editor.record(named("a"), key("name"));
        editor.record(named("ab"), key("name"));
        editor.record(named("abc"), key("path"));
        assert_eq!(editor.undone(&named("now")).unwrap().name, "abc");
        assert_eq!(editor.undone(&named("abc")).unwrap().name, "a");
        assert!(editor.undone(&named("a")).is_none());
        assert_eq!(editor.redone(&named("a")).unwrap().name, "abc");
    }
}
