//! A box whose background and border follow the pointer: iced containers
//! have no hover state, so a field's hover border and a table row's hover
//! tint are drawn by this wrapper behind its content.

use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::container;
use iced::{Element, Event, Length, Rectangle, Size, Vector};

/// Wraps `content`; `style(hovered)` gives the box drawn behind it.
pub fn hover_box<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    style: impl Fn(bool) -> container::Style + 'a,
) -> Element<'a, M> {
    Element::new(HoverBox {
        content: content.into(),
        style: Box::new(move |hovered, _| style(hovered)),
        tracks_focus: false,
    })
}

pub fn focus_box<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    style: impl Fn(bool, bool) -> container::Style + 'a,
) -> Element<'a, M> {
    Element::new(HoverBox {
        content: content.into(),
        style: Box::new(style),
        tracks_focus: true,
    })
}

struct HoverBox<'a, M> {
    content: Element<'a, M>,
    style: Box<dyn Fn(bool, bool) -> container::Style + 'a>,
    tracks_focus: bool,
}

#[derive(Default)]
struct State {
    hover: crate::ui::animation::Fade,
    focused: bool,
    now: Option<iced::time::Instant>,
}

fn color_of(background: Option<iced::Background>) -> iced::Color {
    match background {
        Some(iced::Background::Color(color)) => color,
        _ => iced::Color::TRANSPARENT,
    }
}

fn blend(rest: container::Style, hot: container::Style, t: f32) -> container::Style {
    use crate::ui::animation::{lerp, mix};
    container::Style {
        background: Some(iced::Background::Color(mix(
            color_of(rest.background),
            color_of(hot.background),
            t,
        ))),
        border: iced::Border {
            color: mix(rest.border.color, hot.border.color, t),
            width: lerp(rest.border.width, hot.border.width, t),
            radius: hot.border.radius,
        },
        ..hot
    }
}

impl<M> Widget<M, iced::Theme, iced::Renderer> for HoverBox<'_, M> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(State::default())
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
        let hovered = cursor.is_over(layout.bounds());
        let state = tree.state.downcast_mut::<State>();
        let now = match event {
            Event::Window(iced::window::Event::RedrawRequested(now)) => *now,
            _ => iced::time::Instant::now(),
        };
        state.now = Some(now);
        if state.hover.set(hovered, now) || state.hover.running(now) {
            shell.request_redraw();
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
        if !self.tracks_focus {
            return;
        }
        let mut probe = crate::ui::widgets::typing_scope::FocusProbe(false);
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut probe);
        let state = tree.state.downcast_mut::<State>();
        if probe.0 != state.focused {
            state.focused = probe.0;
            shell.request_redraw();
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
        let state = tree.state.downcast_ref::<State>();
        let level = state.now.map_or(0.0, |now| state.hover.level(now));
        let fill = if level <= 0.0 {
            (self.style)(false, state.focused)
        } else if level >= 1.0 {
            (self.style)(true, state.focused)
        } else {
            blend(
                (self.style)(false, state.focused),
                (self.style)(true, state.focused),
                level,
            )
        };
        container::draw_background(renderer, &fill, layout.bounds());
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
