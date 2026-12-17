use std::time::Duration;

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer};
use iced::time::Instant;
use iced::{
    Background, Border, Color, Element, Event, Length, Rectangle, Shadow, Size, Vector, window,
};

use crate::ui::animation::{Tween, lerp};

const SLIDE: Duration = Duration::from_millis(180);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    pub track: Color,
    pub pill: Color,
    pub hover: Color,
    pub shadow: Color,
}

impl Colors {
    pub fn from_tokens(t: &crate::ui::theme::Tokens) -> Self {
        let brightness = |c: Color| c.r + c.g + c.b;
        let (track, pill) = if t.dark && brightness(t.raised) < brightness(t.surface) {
            (t.raised, t.surface)
        } else {
            (t.surface, t.raised)
        };
        Self {
            track,
            pill,
            hover: crate::ui::animation::mix(track, pill, 0.55),
            shadow: t.shadow,
        }
    }
}

pub fn segmented<'a, M: 'a>(
    segments: impl Into<Element<'a, M>>,
    active: Option<usize>,
    colors: Colors,
    radius: f32,
) -> Element<'a, M> {
    Element::new(Segmented {
        content: segments.into(),
        active,
        colors,
        radius,
    })
}

struct Segmented<'a, M> {
    content: Element<'a, M>,
    active: Option<usize>,
    colors: Colors,
    radius: f32,
}

#[derive(Default)]
struct State {
    active: Option<usize>,
    from: Option<Rectangle>,
    slide: Option<Tween>,
    now: Option<Instant>,
}

impl State {
    fn pill(&self, target: Rectangle) -> Rectangle {
        match (self.from, self.slide, self.now) {
            (Some(from), Some(slide), Some(now)) => between(from, target, slide.value(now)),
            _ => target,
        }
    }
}

fn between(from: Rectangle, to: Rectangle, t: f32) -> Rectangle {
    Rectangle {
        x: lerp(from.x, to.x, t),
        y: lerp(from.y, to.y, t),
        width: lerp(from.width, to.width, t),
        height: lerp(from.height, to.height, t),
    }
}

fn segment_bounds(layout: Layout<'_>, index: Option<usize>) -> Option<Rectangle> {
    index
        .and_then(|i| layout.children().nth(i))
        .map(|child| child.bounds())
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for Segmented<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            active: self.active,
            ..State::default()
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
            if state.active != self.active {
                let shown = segment_bounds(layout, state.active).map(|old| state.pill(old));
                state.from = shown;
                state.slide = shown.map(|_| Tween::new(0.0, 1.0, *now, SLIDE));
                state.active = self.active;
            }
            state.now = Some(*now);
            match state.slide {
                Some(slide) if !slide.done(*now) => shell.request_redraw(),
                Some(_) => {
                    state.slide = None;
                    state.from = None;
                }
                None => {}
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
        renderer.fill_quad(
            renderer::Quad {
                bounds: layout.bounds(),
                border: Border {
                    radius: self.radius.into(),
                    ..Border::default()
                },
                ..renderer::Quad::default()
            },
            Background::Color(self.colors.track),
        );
        if let Some(target) = segment_bounds(layout, self.active) {
            let state = tree.state.downcast_ref::<State>();
            renderer.fill_quad(
                renderer::Quad {
                    bounds: state.pill(target),
                    border: Border {
                        radius: (self.radius - 2.0).max(0.0).into(),
                        ..Border::default()
                    },
                    shadow: Shadow {
                        color: self.colors.shadow,
                        offset: Vector::new(0.0, 1.0),
                        blur_radius: 3.0,
                    },
                    ..renderer::Quad::default()
                },
                Background::Gradient(iced::Gradient::Linear(
                    iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                        .add_stop(
                            0.0,
                            crate::ui::animation::mix(self.colors.pill, Color::WHITE, 0.08),
                        )
                        .add_stop(1.0, self.colors.pill),
                )),
            );
        }
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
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

    fn rect(x: f32, width: f32) -> Rectangle {
        Rectangle {
            x,
            y: 2.0,
            width,
            height: 24.0,
        }
    }

    #[test]
    fn the_pill_slides_from_the_old_segment_to_the_new_one() {
        let now = Instant::now();
        let mut state = State {
            active: Some(1),
            from: Some(rect(0.0, 40.0)),
            slide: Some(Tween::new(0.0, 1.0, now, SLIDE)),
            now: Some(now),
        };
        assert_eq!(state.pill(rect(100.0, 60.0)), rect(0.0, 40.0));
        state.now = Some(now + SLIDE);
        assert_eq!(state.pill(rect(100.0, 60.0)), rect(100.0, 60.0));
    }

    #[test]
    fn without_a_slide_the_pill_sits_on_its_segment() {
        assert_eq!(State::default().pill(rect(10.0, 30.0)), rect(10.0, 30.0));
    }
}
