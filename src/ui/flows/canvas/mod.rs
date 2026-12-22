//! The nodes and their connections, drawn and moved with the pointer.

mod draw;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use iced::widget::Action;
use iced::widget::canvas::{Geometry, Program};
use iced::{Event, Point, Rectangle, Renderer, Size, Theme, Vector, keyboard, mouse};
use rustman_core::domain::collection::SavedRequest;
use rustman_core::flow::{Flow, Node, NodeId, Port};

use crate::message::{FlowEdit, FlowMsg, Message, ViewChange};
use crate::state::flows::{FlowEditor, NODE_SIZE, node_bounds};
use crate::ui::theme::Tokens;

/// How near a port the pointer grabs it, on the screen.
const PORT_REACH: f32 = 11.0;
/// Travel that turns a press into a drag.
const DRAG_FROM: f32 = 4.0;
const LINE_SCROLL: f32 = 40.0;
const ZOOM_PER_PIXEL: f32 = 0.002;

pub(super) struct FlowCanvas<'a> {
    pub t: &'static Tokens,
    pub flow: &'a Flow,
    pub editor: &'a FlowEditor,
    pub requests: HashMap<&'a str, &'a SavedRequest>,
    pub has_keys: bool,
    /// The request being dragged over from the tree.
    pub dropping: Option<&'a str>,
}

#[derive(Debug, Default)]
pub(super) struct Pointer {
    gesture: Option<Gesture>,
    modifiers: keyboard::Modifiers,
}

#[derive(Debug, Clone, PartialEq)]
enum Gesture {
    Panning {
        last: Point,
    },
    Moving {
        node: NodeId,
        from: Point,
        by: Vector,
        is_drag: bool,
    },
    Connecting {
        node: NodeId,
        port: Port,
        from: Point,
        to: Point,
    },
}

/// Where a node's port is, in the flow.
fn port_at(bounds: Rectangle, ports: &[Port], port: Port) -> Point {
    let place = ports.iter().position(|other| *other == port).unwrap_or(0);
    let share = (place + 1) as f32 / (ports.len() + 1) as f32;
    Point::new(bounds.x + bounds.width, bounds.y + bounds.height * share)
}

fn entrance(bounds: Rectangle) -> Point {
    Point::new(bounds.x, bounds.center_y())
}

fn act(msg: FlowMsg) -> Action<Message> {
    Action::publish(Message::Flows(msg)).and_capture()
}

fn edit(edit: FlowEdit) -> Action<Message> {
    act(FlowMsg::Edited(edit))
}

impl FlowCanvas<'_> {
    fn node_under(&self, at: Point) -> Option<&Node> {
        self.flow
            .nodes
            .iter()
            .rev()
            .find(|node| node_bounds(node).contains(at))
    }

    fn port_under(&self, at: Point) -> Option<(&Node, Port)> {
        let reach = PORT_REACH / self.editor.viewport.zoom;
        self.flow.nodes.iter().rev().find_map(|node| {
            let ports = node.kind.ports();
            ports
                .iter()
                .find(|port| port_at(node_bounds(node), ports, **port).distance(at) <= reach)
                .map(|port| (node, *port))
        })
    }

    fn pressed(&self, pointer: &mut Pointer, at: Point, size: Size) -> Action<Message> {
        let place = self.editor.viewport.to_flow(at, size);
        if let Some((node, port)) = self.port_under(place) {
            pointer.gesture = Some(Gesture::Connecting {
                node: node.id.clone(),
                port,
                from: at,
                to: at,
            });
            return act(FlowMsg::NodeSelected(Some(node.id.clone())));
        }
        if let Some(node) = self.node_under(place) {
            pointer.gesture = Some(Gesture::Moving {
                node: node.id.clone(),
                from: at,
                by: Vector::ZERO,
                is_drag: false,
            });
            return act(FlowMsg::NodeSelected(Some(node.id.clone())));
        }
        pointer.gesture = Some(Gesture::Panning { last: at });
        act(FlowMsg::NodeSelected(None))
    }

    fn moved(&self, pointer: &mut Pointer, now: Point) -> Option<Action<Message>> {
        match pointer.gesture.as_mut()? {
            Gesture::Panning { last } => {
                let by = now - *last;
                *last = now;
                let viewport = self.editor.viewport.panned(by);
                Some(act(FlowMsg::View(ViewChange::To(viewport))))
            }
            Gesture::Moving {
                from, by, is_drag, ..
            } => {
                *by = now - *from;
                *is_drag |= from.distance(now) >= DRAG_FROM;
                Some(Action::request_redraw().and_capture())
            }
            Gesture::Connecting { to, .. } => {
                *to = now;
                Some(Action::request_redraw().and_capture())
            }
        }
    }

    fn released(&self, pointer: &mut Pointer, size: Size) -> Option<Action<Message>> {
        match pointer.gesture.take()? {
            Gesture::Panning { .. } | Gesture::Moving { is_drag: false, .. } => {
                Some(Action::capture())
            }
            Gesture::Moving { node, by, .. } => {
                let bounds = self.flow.node(&node).map(node_bounds)?;
                let to = bounds.position() + by * self.editor.viewport.zoom.recip();
                Some(edit(FlowEdit::NodeMoved { node, to }))
            }
            Gesture::Connecting { from, to, .. } if from.distance(to) < DRAG_FROM => {
                Some(Action::capture())
            }
            Gesture::Connecting { node, port, to, .. } => {
                let place = self.editor.viewport.to_flow(to, size);
                let target = self.node_under(place).map(|node| node.id.clone());
                Some(edit(FlowEdit::Connected {
                    from: node,
                    port,
                    to: target,
                }))
            }
        }
    }

    fn scrolled(
        &self,
        modifiers: keyboard::Modifiers,
        delta: mouse::ScrollDelta,
        at: Point,
        size: Size,
    ) -> Action<Message> {
        let by = match delta {
            mouse::ScrollDelta::Lines { x, y } => Vector::new(x, y) * LINE_SCROLL,
            mouse::ScrollDelta::Pixels { x, y } => Vector::new(x, y),
        };
        let viewport = self.editor.viewport;
        let viewport = if modifiers.command() {
            viewport.zoomed((by.y * ZOOM_PER_PIXEL).exp(), at, size)
        } else if modifiers.shift() && by.x == 0.0 {
            viewport.panned(Vector::new(by.y, 0.0))
        } else {
            viewport.panned(by)
        };
        act(FlowMsg::View(ViewChange::To(viewport)))
    }
}

impl Program<Message> for FlowCanvas<'_> {
    type State = Pointer;

    fn update(
        &self,
        pointer: &mut Pointer,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let size = bounds.size();
        let inside = cursor.position_in(bounds);
        match event {
            Event::Window(iced::window::Event::RedrawRequested(_))
                if self.editor.canvas_size != Some(size) =>
            {
                Some(Action::publish(Message::Flows(FlowMsg::CanvasResized(
                    size,
                ))))
            }
            Event::Window(iced::window::Event::Unfocused) => {
                pointer.gesture = None;
                None
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                pointer.modifiers = *modifiers;
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) => match (button, inside) {
                (mouse::Button::Left, Some(at)) => Some(self.pressed(pointer, at, size)),
                (mouse::Button::Middle, Some(at)) => {
                    pointer.gesture = Some(Gesture::Panning { last: at });
                    Some(Action::capture())
                }
                (_, None) if self.editor.canvas_focused => {
                    Some(Action::publish(Message::Flows(FlowMsg::CanvasLeft)))
                }
                _ => None,
            },
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let now = cursor.position()? - bounds.position();
                self.moved(pointer, Point::new(now.x, now.y))
            }
            Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left | mouse::Button::Middle,
            )) => {
                if let (None, Some(request_id), Some(at)) =
                    (&pointer.gesture, self.dropping, inside)
                {
                    return Some(Action::publish(Message::Flows(FlowMsg::Edited(
                        FlowEdit::RequestDropped {
                            request_id: request_id.to_owned(),
                            at: self.editor.viewport.to_flow(at, size),
                        },
                    ))));
                }
                self.released(pointer, size)
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                Some(self.scrolled(pointer.modifiers, *delta, inside?, size))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        pointer: &Pointer,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let over = cursor.position_in(bounds);
        vec![draw::draw(self, pointer, renderer, bounds.size(), over)]
    }

    fn mouse_interaction(
        &self,
        pointer: &Pointer,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        match &pointer.gesture {
            Some(Gesture::Panning { .. } | Gesture::Moving { is_drag: true, .. }) => {
                return mouse::Interaction::Grabbing;
            }
            Some(Gesture::Connecting { .. }) => return mouse::Interaction::Crosshair,
            _ => {}
        }
        let Some(at) = cursor.position_in(bounds) else {
            return mouse::Interaction::default();
        };
        let place = self.editor.viewport.to_flow(at, bounds.size());
        if self.dropping.is_some() {
            mouse::Interaction::Copy
        } else if self.port_under(place).is_some() {
            mouse::Interaction::Crosshair
        } else if self.node_under(place).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

/// The size of a node dropped at the pointer.
fn dropped_bounds(at: Point) -> Rectangle {
    let corner = at - Vector::new(NODE_SIZE.width / 2.0, NODE_SIZE.height / 2.0);
    Rectangle::new(corner, NODE_SIZE)
}
