use std::time::Duration;

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::Instant;
use iced::{
    Background, Color, Element, Event, Length, Rectangle, Size, Transformation, Vector, window,
};

use crate::ui::animation::{ease_out_cubic, lerp, progress};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entrance {
    pub duration: Duration,
    pub from_scale: f32,
    pub from_offset: Vector,
    pub backdrop: Option<Color>,
    pub cover: Option<Color>,
}

impl Entrance {
    pub const POP: Entrance = Entrance {
        duration: Duration::from_millis(220),
        from_scale: 0.96,
        from_offset: Vector::new(0.0, 10.0),
        backdrop: None,
        cover: None,
    };

    pub const DROP: Entrance = Entrance {
        duration: Duration::from_millis(150),
        from_scale: 0.97,
        from_offset: Vector::new(0.0, -6.0),
        backdrop: None,
        cover: None,
    };

    pub const fn reveal(cover: Color) -> Entrance {
        Entrance {
            duration: Duration::from_millis(260),
            from_scale: 1.0,
            from_offset: Vector::new(0.0, 8.0),
            backdrop: None,
            cover: Some(cover),
        }
    }

    pub const fn backdrop(self, color: Color) -> Entrance {
        Entrance {
            backdrop: Some(color),
            ..self
        }
    }
}

pub fn motion<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    entrance: Entrance,
    key: u64,
) -> Element<'a, M> {
    Element::new(Motion {
        content: content.into(),
        entrance,
        key,
    })
}

struct Motion<'a, M> {
    content: Element<'a, M>,
    entrance: Entrance,
    key: u64,
}

struct State {
    key: u64,
    start: Option<Instant>,
    now: Option<Instant>,
}

impl State {
    fn eased(&self, duration: Duration) -> f32 {
        match (self.start, self.now) {
            (Some(start), Some(now)) => ease_out_cubic(progress(start, duration, now)),
            _ => 0.0,
        }
    }
}

fn faded(color: Color, amount: f32) -> Color {
    Color {
        a: color.a * amount,
        ..color
    }
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for Motion<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            key: self.key,
            start: None,
            now: None,
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<State>();
            if state.key != self.key {
                state.key = self.key;
                state.start = None;
            }
            let start = *state.start.get_or_insert(*now);
            state.now = Some(*now);
            if now.saturating_duration_since(start) < self.entrance.duration {
                shell.request_redraw();
            }
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let p = state.eased(self.entrance.duration);
        let bounds = layout.bounds();
        if let Some(color) = self.entrance.backdrop {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: *viewport,
                    ..renderer::Quad::default()
                },
                Background::Color(faded(color, p)),
            );
        }
        if p >= 1.0 {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
            return;
        }
        let scale = lerp(self.entrance.from_scale, 1.0, p);
        let offset = self.entrance.from_offset * (1.0 - p);
        let center = bounds.center();
        let transformation = Transformation::translate(center.x + offset.x, center.y + offset.y)
            * Transformation::scale(scale)
            * Transformation::translate(-center.x, -center.y);
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_transformation(transformation, |renderer| {
                self.content.as_widget().draw(
                    &tree.children[0],
                    renderer,
                    theme,
                    style,
                    layout,
                    cursor,
                    viewport,
                );
            });
        });
        if let Some(cover) = self.entrance.cover {
            renderer.with_layer(bounds, |renderer| {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds,
                        ..renderer::Quad::default()
                    },
                    Background::Color(faded(cover, 1.0 - p)),
                );
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entrance_starts_at_rest_and_lands_at_full() {
        let now = Instant::now();
        let mut state = State {
            key: 0,
            start: None,
            now: None,
        };
        assert_eq!(
            state.eased(Entrance::POP.duration),
            0.0,
            "drawn before the first frame: the starting pose"
        );
        state.start = Some(now);
        state.now = Some(now + Entrance::POP.duration);
        assert_eq!(state.eased(Entrance::POP.duration), 1.0);
    }
}
