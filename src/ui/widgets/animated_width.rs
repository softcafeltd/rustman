use std::time::Duration;

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::Instant;
use iced::{Element, Event, Length, Rectangle, Size, Vector, window};

use crate::ui::animation::Tween;

const RESIZE: Duration = Duration::from_millis(200);

pub fn animated_width<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    width: f32,
    mode: bool,
) -> Element<'a, M> {
    Element::new(AnimatedWidth {
        content: content.into(),
        width,
        mode,
    })
}

struct AnimatedWidth<'a, M> {
    content: Element<'a, M>,
    width: f32,
    mode: bool,
}

struct State {
    target: f32,
    mode: bool,
    tween: Option<Tween>,
}

impl State {
    fn width(&self, now: Instant) -> f32 {
        self.tween.map_or(self.target, |tween| tween.value(now))
    }

    fn retarget(&mut self, target: f32, mode: bool, now: Instant) {
        if mode != self.mode {
            self.tween = Some(Tween::new(self.width(now), target, now, RESIZE));
            self.mode = mode;
        } else if target != self.target {
            self.tween = None;
        }
        self.target = target;
    }
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for AnimatedWidth<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            target: self.width,
            mode: self.mode,
            tween: None,
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, self.content.as_widget().size().height)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let now = Instant::now();
        let state = tree.state.downcast_mut::<State>();
        state.retarget(self.width, self.mode, now);
        let width = state.width(now);
        let loose = layout::Limits::new(Size::ZERO, Size::new(f32::INFINITY, limits.max().height));
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &loose);
        let height = child.size().height;
        layout::Node::with_children(Size::new(width, height), vec![child])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(child) = layout.children().next() {
            self.content
                .as_widget_mut()
                .operate(&mut tree.children[0], child, renderer, operation);
        }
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
            match state.tween {
                Some(tween) if tween.done(*now) => {
                    state.tween = None;
                    shell.invalidate_layout();
                }
                Some(_) => {
                    shell.invalidate_layout();
                    shell.request_redraw();
                }
                None => {}
            }
        }
        if let Some(child) = layout.children().next() {
            let cursor = if cursor.is_over(layout.bounds()) {
                cursor
            } else {
                mouse::Cursor::Unavailable
            };
            self.content.as_widget_mut().update(
                &mut tree.children[0],
                event,
                child,
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let Some(child) = layout.children().next() else {
            return mouse::Interaction::None;
        };
        if !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            child,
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
        let Some(child) = layout.children().next() else {
            return;
        };
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        renderer.with_layer(clip, |renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child,
                cursor,
                &clip,
            );
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        let child = layout.children().next()?;
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            child,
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
    fn switching_mode_eases_from_where_the_box_is_now() {
        let now = Instant::now();
        let mut state = State {
            target: 48.0,
            mode: true,
            tween: None,
        };
        state.retarget(48.0, true, now);
        assert!(state.tween.is_none(), "nothing changed, nothing to animate");
        state.retarget(300.0, false, now);
        assert_eq!(state.width(now), 48.0);
        assert_eq!(state.width(now + RESIZE), 300.0);
        let mid = now + RESIZE / 2;
        let from = state.width(mid);
        state.retarget(48.0, true, mid);
        assert_eq!(
            state.width(mid),
            from,
            "reversing mid-way starts from the current width"
        );
    }

    #[test]
    fn resizing_within_a_mode_follows_at_once() {
        let now = Instant::now();
        let mut state = State {
            target: 300.0,
            mode: false,
            tween: None,
        };
        state.retarget(320.0, false, now);
        assert!(state.tween.is_none());
        assert_eq!(state.width(now), 320.0, "a splitter drag is not delayed");
    }
}
