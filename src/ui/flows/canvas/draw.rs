use iced::widget::canvas::path::Builder;
use iced::widget::canvas::{Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Vector, alignment, border};
use rustman_core::flow::{FlowEnd, GRID, Node, NodeId, NodeKind, Severity};

use crate::state::flows::{Step, Viewport, node_bounds, port_label};
use crate::ui::theme::{HAIRLINE, RADIUS_SM, SPACE_LG, SPACE_MD, TEXT_CAPTION, TEXT_MD, Tokens};
use crate::ui::tree_label::{Face, Measured};

use super::{FlowCanvas, Gesture, Pointer, dropped_bounds, entrance, port_at};

const PORT_RADIUS: f32 = 4.5;
const EDGE_WIDTH: f32 = 1.5;
const SELECTED_WIDTH: f32 = 2.0;
/// How far a connection leaves a node before it turns.
const BEND: f32 = 60.0;
const ARROW: f32 = 7.0;
const DOTS_FROM_ZOOM: f32 = 0.5;
const DOT_EVERY: f32 = 2.0 * GRID as f32;

pub(super) fn draw(
    canvas: &FlowCanvas<'_>,
    pointer: &Pointer,
    renderer: &Renderer,
    size: Size,
    over: Option<Point>,
) -> Geometry {
    let mut frame = Frame::new(renderer, size);
    let mut pen = Pen {
        t: canvas.t,
        frame: &mut frame,
        view: canvas.editor.viewport,
        size,
    };
    pen.dots();
    let shown = |node: &Node| placed(node, pointer, canvas.editor.viewport.zoom);
    for edge in &canvas.flow.edges {
        let Some((from, to)) = canvas.flow.node(&edge.from).zip(canvas.flow.node(&edge.to)) else {
            continue;
        };
        let is_moving_away = matches!(
            &pointer.gesture,
            Some(Gesture::Connecting { node, port, from, to })
                if *node == edge.from && *port == edge.port && from != to
        );
        if is_moving_away {
            continue;
        }
        let was_taken = canvas
            .editor
            .run
            .taken
            .contains(&(edge.from.clone(), edge.port));
        let start = port_at(shown(from), from.kind.ports(), edge.port);
        let color = if was_taken {
            canvas.t.accent
        } else {
            canvas.t.border_strong
        };
        pen.connection(start, entrance(shown(to)), color);
    }
    for node in &canvas.flow.nodes {
        pen.node(canvas, node, shown(node));
    }
    if let Some(Gesture::Connecting {
        node,
        port,
        to,
        from,
        ..
    }) = &pointer.gesture
        && from != to
        && let Some(node) = canvas.flow.node(node)
    {
        let start = port_at(node_bounds(node), node.kind.ports(), *port);
        let end = canvas.editor.viewport.to_flow(*to, size);
        if let Some(target) = canvas.node_under(end) {
            pen.outline(node_bounds(target), canvas.t.accent, SELECTED_WIDTH);
        }
        pen.connection(start, end, canvas.t.accent);
    }
    if let Some(at) = over.filter(|_| canvas.dropping.is_some()) {
        let place = canvas.editor.viewport.to_flow(at, size);
        pen.outline(dropped_bounds(place), canvas.t.accent, SELECTED_WIDTH);
    }
    if canvas.flow.nodes.is_empty() {
        pen.hint();
    }
    frame.into_geometry()
}

/// A node's bounds, moved along while it is dragged.
fn placed(node: &Node, pointer: &Pointer, zoom: f32) -> Rectangle {
    let bounds = node_bounds(node);
    match &pointer.gesture {
        Some(Gesture::Moving {
            node: moving,
            by,
            is_drag: true,
            ..
        }) if *moving == node.id => bounds + *by * zoom.recip(),
        _ => bounds,
    }
}

struct Pen<'a> {
    t: &'static Tokens,
    frame: &'a mut Frame,
    view: Viewport,
    size: Size,
}

struct Label<'a> {
    text: &'a str,
    at: Point,
    size: f32,
    face: Face,
    color: Color,
    align: iced::widget::text::Alignment,
}

impl Pen<'_> {
    fn to_screen(&self, at: Point) -> Point {
        self.view.to_screen(at, self.size)
    }

    fn rectangle(&self, bounds: Rectangle) -> Rectangle {
        Rectangle::new(
            self.to_screen(bounds.position()),
            bounds.size() * self.view.zoom,
        )
    }

    fn is_shown(&self, on_screen: Rectangle) -> bool {
        Rectangle::with_size(self.size)
            .expand(BEND)
            .intersects(&on_screen)
    }

    fn dots(&mut self) {
        if self.view.zoom < DOTS_FROM_ZOOM {
            return;
        }
        let first = self.view.to_flow(Point::ORIGIN, self.size);
        let start = self.to_screen(Point::new(
            (first.x / DOT_EVERY).ceil() * DOT_EVERY,
            (first.y / DOT_EVERY).ceil() * DOT_EVERY,
        ));
        let step = DOT_EVERY * self.view.zoom;
        let dots = Path::new(|path| {
            let mut x = start.x;
            while x < self.size.width {
                let mut y = start.y;
                while y < self.size.height {
                    path.rectangle(Point::new(x, y), Size::new(HAIRLINE, HAIRLINE));
                    y += step;
                }
                x += step;
            }
        });
        self.frame.fill(&dots, self.t.border_strong);
    }

    fn outline(&mut self, bounds: Rectangle, color: Color, width: f32) {
        let path = self.rounded(bounds);
        self.frame
            .stroke(&path, Stroke::default().with_color(color).with_width(width));
    }

    fn rounded(&self, bounds: Rectangle) -> Path {
        let on_screen = self.rectangle(bounds);
        let radius = border::Radius::from(RADIUS_SM * self.view.zoom);
        Path::rounded_rectangle(on_screen.position(), on_screen.size(), radius)
    }

    fn connection(&mut self, from: Point, to: Point, color: Color) {
        let zoom = self.view.zoom;
        let (from, to) = (self.to_screen(from), self.to_screen(to));
        let bend = ((to.x - from.x).abs() / 2.0).max(BEND * zoom);
        let tip = to - Vector::new(PORT_RADIUS * zoom, 0.0);
        let base = tip - Vector::new(ARROW * zoom, 0.0);
        let line = Path::new(|path: &mut Builder| {
            path.move_to(from);
            path.bezier_curve_to(
                from + Vector::new(bend, 0.0),
                base - Vector::new(bend, 0.0),
                base,
            );
        });
        self.frame.stroke(
            &line,
            Stroke::default().with_color(color).with_width(EDGE_WIDTH),
        );
        let half = ARROW * zoom / 2.0;
        let arrow = Path::new(|path: &mut Builder| {
            path.move_to(tip);
            path.line_to(base + Vector::new(0.0, half));
            path.line_to(base - Vector::new(0.0, half));
            path.close();
        });
        self.frame.fill(&arrow, color);
    }

    fn label(&mut self, label: Label<'_>) {
        let position = self.to_screen(label.at);
        self.frame.fill_text(Text {
            content: label.text.to_owned(),
            position,
            color: label.color,
            size: Pixels(label.size * self.view.zoom),
            font: label.face.font(),
            align_x: label.align,
            align_y: alignment::Vertical::Center,
            ..Text::default()
        });
    }

    fn node(&mut self, canvas: &FlowCanvas<'_>, node: &Node, bounds: Rectangle) {
        if !self.is_shown(self.rectangle(bounds)) {
            return;
        }
        let t = self.t;
        let editor = canvas.editor;
        let shape = self.rounded(bounds);
        self.frame.fill(&shape, t.surface);
        let is_selected = editor.selected.as_ref() == Some(&node.id);
        let state = run_state(canvas, &node.id);
        let color = match (is_selected, state, problem(canvas, &node.id)) {
            (true, ..) if canvas.has_keys => t.accent,
            (true, ..) => t.text_muted,
            (false, Some(state), _) => state.color(t),
            (false, None, Some(Severity::Error)) => t.status.error,
            (false, None, Some(Severity::Warning)) => t.status.warning,
            (false, None, None) => t.border_strong,
        };
        let width = if is_selected {
            SELECTED_WIDTH
        } else {
            HAIRLINE
        };
        self.outline(bounds, color, width);

        let left = bounds.x + SPACE_LG;
        let title_y = bounds.y + bounds.height * 0.34;
        let detail_y = bounds.y + bounds.height * 0.70;
        let room = bounds.width - 2.0 * SPACE_LG;
        let mut title_room = room;
        if let Some(state) = state {
            let label = state_label(editor.run.step_of(&node.id), state);
            title_room -=
                Measured::new(label.as_str(), TEXT_CAPTION, Face::Mono).width() + SPACE_MD;
            self.label(Label {
                text: &label,
                at: Point::new(bounds.x + bounds.width - SPACE_LG, title_y),
                size: TEXT_CAPTION,
                face: Face::Mono,
                color: state.color(t),
                align: iced::widget::text::Alignment::Right,
            });
        }
        let title = if node.name.trim().is_empty() {
            "Unnamed"
        } else {
            node.name.as_str()
        };
        self.fitted(
            title,
            left,
            title_y,
            (TEXT_MD, Face::Medium, t.text),
            title_room,
        );
        let mut detail_left = left;
        if let NodeKind::Request { request_id } = &node.kind
            && let Some(request) = canvas.requests.get(request_id.as_str())
        {
            let method = request.method.as_str();
            self.label(Label {
                text: method,
                at: Point::new(left, detail_y),
                size: TEXT_CAPTION,
                face: Face::Mono,
                color: t.method_color(method),
                align: iced::widget::text::Alignment::Left,
            });
            detail_left += Measured::new(method, TEXT_CAPTION, Face::Mono).width() + SPACE_MD;
        }
        let detail = detail(canvas, &node.kind);
        let style = (TEXT_CAPTION, Face::Regular, t.text_muted);
        self.fitted(
            &detail,
            detail_left,
            detail_y,
            style,
            room - (detail_left - left),
        );

        if canvas.flow.entry == node.id {
            self.label(Label {
                text: "Start",
                at: Point::new(bounds.x, bounds.y - SPACE_MD),
                size: TEXT_CAPTION,
                face: Face::Regular,
                color: t.text_muted,
                align: iced::widget::text::Alignment::Left,
            });
        }
        self.ports(node, bounds);
    }

    fn ports(&mut self, node: &Node, bounds: Rectangle) {
        let t = self.t;
        let radius = PORT_RADIUS * self.view.zoom;
        let ports = node.kind.ports();
        for port in ports {
            let at = port_at(bounds, ports, *port);
            let dot = Path::circle(self.to_screen(at), radius);
            self.frame.fill(&dot, t.canvas);
            self.frame.stroke(
                &dot,
                Stroke::default()
                    .with_color(t.text_muted)
                    .with_width(EDGE_WIDTH),
            );
            if ports.len() > 1 {
                self.label(Label {
                    text: port_label(*port),
                    at: at + Vector::new(SPACE_MD, -SPACE_MD),
                    size: TEXT_CAPTION,
                    face: Face::Regular,
                    color: t.text_muted,
                    align: iced::widget::text::Alignment::Left,
                });
            }
        }
    }

    fn fitted(
        &mut self,
        content: &str,
        x: f32,
        y: f32,
        (size, face, color): (f32, Face, Color),
        room: f32,
    ) {
        let line = content.lines().next().unwrap_or_default();
        let cut = Measured::new(line, size, face).fitted(room);
        self.label(Label {
            text: cut.as_deref().unwrap_or(line),
            at: Point::new(x, y),
            size,
            face,
            color,
            align: iced::widget::text::Alignment::Left,
        });
    }

    fn hint(&mut self) {
        let lines = [
            ("Build a flow", Face::Medium, self.t.text),
            (
                "Drag requests here from the tree, or pick one under Add node.",
                Face::Regular,
                self.t.text_muted,
            ),
            (
                "Then drag from a node's port to the node that follows it.",
                Face::Regular,
                self.t.text_muted,
            ),
        ];
        let middle = Point::new(self.size.width / 2.0, self.size.height / 2.0);
        for (place, (content, face, color)) in lines.into_iter().enumerate() {
            self.frame.fill_text(Text {
                content: content.to_owned(),
                position: middle + Vector::new(0.0, (place as f32 - 1.0) * (SPACE_LG + SPACE_MD)),
                color,
                size: Pixels(TEXT_MD),
                font: face.font(),
                align_x: iced::widget::text::Alignment::Center,
                align_y: alignment::Vertical::Center,
                ..Text::default()
            });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunState {
    Running,
    Passed,
    Failed,
}

impl RunState {
    fn color(self, t: &Tokens) -> Color {
        match self {
            Self::Running => t.accent,
            Self::Passed => t.status.success,
            Self::Failed => t.status.error,
        }
    }
}

fn run_state(canvas: &FlowCanvas<'_>, node: &NodeId) -> Option<RunState> {
    let run = &canvas.editor.run;
    if run.current.as_ref() == Some(node) {
        return Some(RunState::Running);
    }
    let ended_here = matches!(
        run.summary.as_ref().map(|summary| &summary.end),
        Some(FlowEnd::UnhandledFailure { node: at } | FlowEnd::Error { node: Some(at), .. })
            if at == node
    );
    run.failed.get(node).map(|failed| {
        if *failed || ended_here {
            RunState::Failed
        } else {
            RunState::Passed
        }
    })
}

fn state_label(step: Option<&Step>, state: RunState) -> String {
    match (state, step) {
        (RunState::Running, _) => "…".to_owned(),
        (_, Some(step)) => super::super::run::result_label(step),
        (_, None) => String::new(),
    }
}

fn problem(canvas: &FlowCanvas<'_>, node: &NodeId) -> Option<Severity> {
    let own = canvas
        .editor
        .problems
        .iter()
        .filter(|problem| problem.node.as_ref() == Some(node));
    own.map(|problem| problem.severity)
        .min_by_key(|severity| *severity != Severity::Error)
}

fn detail(canvas: &FlowCanvas<'_>, kind: &NodeKind) -> String {
    match kind {
        NodeKind::Request { request_id } => match canvas.requests.get(request_id.as_str()) {
            Some(request) => request.url.clone(),
            None => "Request not found".to_owned(),
        },
        NodeKind::Condition { check } => format!("If {}", check.name()),
        NodeKind::Delay { ms } => format!("Wait {ms} ms"),
        NodeKind::SetVariables { assignments } => {
            let names: Vec<&str> = assignments
                .iter()
                .map(|assignment| assignment.name.trim())
                .filter(|name| !name.is_empty())
                .collect();
            if names.is_empty() {
                "No variables yet".to_owned()
            } else {
                format!("Set {}", names.join(", "))
            }
        }
        NodeKind::ForEach {
            variable, item_var, ..
        } if !variable.trim().is_empty() => format!("Each {item_var} of {variable}"),
        NodeKind::ForEach { .. } => "For each item of a variable".to_owned(),
        NodeKind::Script { source } => {
            let line = source.lines().map(str::trim).find(|line| !line.is_empty());
            line.unwrap_or("Empty script").to_owned()
        }
        NodeKind::Stop => "End the flow here".to_owned(),
    }
}
