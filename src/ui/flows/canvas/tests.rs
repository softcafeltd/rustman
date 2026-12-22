use iced::mouse::{Button, Cursor, ScrollDelta};
use rustman_core::flow::NodeKind;

use super::*;
use crate::state::flows::Viewport;

const BOUNDS: Rectangle = Rectangle {
    x: 100.0,
    y: 50.0,
    width: 800.0,
    height: 600.0,
};

struct Board {
    flow: Flow,
    editor: FlowEditor,
    pointer: Pointer,
}

impl Board {
    /// A delay left of the middle and a stop right of it.
    fn new() -> Self {
        let mut flow = Flow::new("c".to_owned(), "Flow".to_owned());
        flow.add("wait".to_owned(), NodeKind::Delay { ms: 1 }, (-300.0, 0.0));
        flow.add("end".to_owned(), NodeKind::Stop, (100.0, 0.0));
        let mut editor = FlowEditor::new(flow.id.clone(), None);
        editor.canvas_size = Some(BOUNDS.size());
        Self {
            flow,
            editor,
            pointer: Pointer::default(),
        }
    }

    /// Hands over an event with the pointer over a place of the flow.
    fn event(&mut self, event: mouse::Event, place: Point) -> Option<FlowMsg> {
        let at = self.editor.viewport.to_screen(place, BOUNDS.size());
        let at = at + (BOUNDS.position() - Point::ORIGIN);
        let canvas = FlowCanvas {
            t: crate::ui::theme::Tokens::for_theme(0),
            flow: &self.flow,
            editor: &self.editor,
            requests: HashMap::new(),
            has_keys: true,
            dropping: None,
        };
        let event = Event::Mouse(event);
        let action = canvas.update(&mut self.pointer, &event, BOUNDS, Cursor::Available(at))?;
        match action.into_inner().0 {
            Some(Message::Flows(msg)) => Some(msg),
            _ => None,
        }
    }

    fn press(&mut self, place: Point) -> Option<FlowMsg> {
        self.event(mouse::Event::ButtonPressed(Button::Left), place)
    }

    fn travel(&mut self, place: Point) -> Option<FlowMsg> {
        let position = Point::ORIGIN;
        self.event(mouse::Event::CursorMoved { position }, place)
    }

    fn release(&mut self, place: Point) -> Option<FlowMsg> {
        self.event(mouse::Event::ButtonReleased(Button::Left), place)
    }

    fn id(&self, at: usize) -> NodeId {
        self.flow.nodes[at].id.clone()
    }
}

const ON_DELAY: Point = Point::new(-200.0, 30.0);
const PORT: Point = Point::new(-100.0, 30.0);
const ON_STOP: Point = Point::new(200.0, 30.0);
const NOWHERE: Point = Point::new(0.0, 200.0);

#[test]
fn a_node_moves_once_it_is_let_go_and_a_click_only_selects_it() {
    let mut board = Board::new();
    let selected = board.press(ON_DELAY);
    assert!(matches!(selected, Some(FlowMsg::NodeSelected(Some(id))) if id == board.id(0)));
    assert!(board.release(ON_DELAY).is_none(), "nothing moved");

    board.press(ON_DELAY);
    assert!(board.travel(ON_DELAY + Vector::new(50.0, 0.0)).is_none());
    let moved = board.release(ON_DELAY + Vector::new(50.0, 0.0));
    let Some(FlowMsg::Edited(FlowEdit::NodeMoved { node, to })) = moved else {
        panic!("{moved:?}");
    };
    assert_eq!((node, to), (board.id(0), Point::new(-250.0, 0.0)));
}

#[test]
fn a_port_leads_to_the_node_it_is_let_go_over_or_nowhere() {
    let mut board = Board::new();
    for (end, expected) in [(ON_STOP, Some(board.id(1))), (NOWHERE, None)] {
        board.press(PORT);
        board.travel(end);
        let connected = board.release(end);
        let Some(FlowMsg::Edited(FlowEdit::Connected { from, port, to })) = connected else {
            panic!("{connected:?}");
        };
        assert_eq!((from, port, to), (board.id(0), Port::Next, expected));
    }
    board.press(PORT);
    assert!(
        board.release(PORT).is_none(),
        "a click on a port cuts nothing"
    );
}

#[test]
fn the_background_drags_the_view_and_the_wheel_pans_or_zooms() {
    let mut board = Board::new();
    let cleared = board.press(NOWHERE);
    assert!(matches!(cleared, Some(FlowMsg::NodeSelected(None))));
    let shown = |msg: Option<FlowMsg>| -> Viewport {
        match msg {
            Some(FlowMsg::View(ViewChange::To(viewport))) => viewport,
            other => panic!("{other:?}"),
        }
    };
    let dragged = shown(board.travel(NOWHERE + Vector::new(30.0, 10.0)));
    assert_eq!(dragged.center, Point::new(-30.0, -10.0));
    board.release(NOWHERE);

    let wheel = mouse::Event::WheelScrolled {
        delta: ScrollDelta::Pixels { x: 0.0, y: 60.0 },
    };
    let panned = shown(board.event(wheel.clone(), NOWHERE));
    assert_eq!((panned.center.y, panned.zoom), (-60.0, 1.0));
    board.pointer.modifiers = keyboard::Modifiers::COMMAND;
    let zoomed = shown(board.event(wheel, NOWHERE));
    assert!(zoomed.zoom > 1.0);
    let kept = zoomed.to_screen(NOWHERE, BOUNDS.size());
    let before = Viewport::default().to_screen(NOWHERE, BOUNDS.size());
    assert!(kept.distance(before) < 0.01, "the pointer's place stays");
}
