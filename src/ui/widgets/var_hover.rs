use std::time::Duration;

use iced::advanced::text::{self, Paragraph as _, Renderer as _, Span};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::time::Instant;
use iced::{Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Vector, keyboard, window};

use crate::ui::components::menu::{Align, place};

const DWELL: Duration = Duration::from_millis(350);
const GRACE: Duration = Duration::from_millis(300);

type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

#[derive(Debug, Clone, Copy)]
pub struct FieldText<'a> {
    pub value: &'a str,
    pub font: Option<Font>,
    pub size: f32,
    pub pad_x: f32,
    pub scrolls: bool,
}

pub struct Card<'a, M> {
    pub name: &'a str,
    pub panel: Element<'a, M>,
    pub pinned: bool,
}

pub fn var_hover<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    field: FieldText<'a>,
    on_open: impl Fn(String) -> M + 'a,
    card: Option<Card<'a, M>>,
    on_close: M,
) -> Element<'a, M> {
    Element::new(VarHover {
        content: content.into(),
        field,
        on_open: Box::new(on_open),
        card,
        on_close,
    })
}

struct VarHover<'a, M> {
    content: Element<'a, M>,
    field: FieldText<'a>,
    on_open: Box<dyn Fn(String) -> M + 'a>,
    card: Option<Card<'a, M>>,
    on_close: M,
}

struct Shaped {
    text: String,
    size: f32,
    font: Font,
    paragraph: Paragraph,
    names: Vec<Option<String>>,
}

#[derive(Default)]
struct State {
    shaped: Option<Shaped>,
    hovered: Option<usize>,
    since: Option<Instant>,
    shown: bool,
    suppressed: bool,
    anchor_span: Option<usize>,
    left_at: Option<Instant>,
    closing: bool,
}

pub(crate) fn segments(value: &str) -> Vec<(&str, Option<String>)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (range, name) in rustman_core::template::variable_spans(value) {
        if range.start > at {
            out.push((&value[at..range.start], None));
        }
        out.push((&value[range.clone()], Some(name)));
        at = range.end;
    }
    if at < value.len() {
        out.push((&value[at..], None));
    }
    out
}

impl State {
    fn shape(&mut self, field: &FieldText<'_>, font: Font) -> &Shaped {
        let stale = self
            .shaped
            .as_ref()
            .is_none_or(|s| s.text != field.value || s.size != field.size || s.font != font);
        if stale {
            let parts = segments(field.value);
            let spans: Vec<Span<'_, (), Font>> = parts.iter().map(|(part, _)| Span::new(*part)).collect();
            let paragraph = Paragraph::with_spans(text::Text {
                content: &spans[..],
                bounds: Size::INFINITE,
                size: Pixels(field.size),
                line_height: text::LineHeight::default(),
                font,
                align_x: text::Alignment::Default,
                align_y: iced::alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            });
            self.shaped = Some(Shaped {
                text: field.value.to_owned(),
                size: field.size,
                font,
                paragraph,
                names: parts.into_iter().map(|(_, name)| name).collect(),
            });
            self.hovered = None;
            self.anchor_span = None;
        }
        self.shaped.as_ref().expect("shaped above")
    }

    fn hit(&mut self, field: &FieldText<'_>, font: Font, bounds: Rectangle, at: Point) -> Option<(usize, String)> {
        let shaped = self.shape(field, font);
        if field.scrolls && shaped.paragraph.min_width() > bounds.width - 2.0 * field.pad_x {
            return None;
        }
        let local = Point::new(at.x - bounds.x - field.pad_x, shaped.paragraph.min_height() / 2.0);
        let index = shaped.paragraph.hit_span(local)?;
        let name = shaped.names.get(index)?.clone()?;
        Some((index, name))
    }

    fn anchor(&mut self, field: &FieldText<'_>, font: Font, bounds: Rectangle, name: &str) -> Rectangle {
        let remembered = self.anchor_span;
        let shaped = self.shape(field, font);
        let index = remembered
            .filter(|i| shaped.names.get(*i).and_then(Option::as_deref) == Some(name))
            .or_else(|| shaped.names.iter().position(|n| n.as_deref() == Some(name)));
        let span = index.and_then(|i| shaped.paragraph.span_bounds(i).into_iter().next());
        match span {
            Some(span) => Rectangle {
                x: bounds.x + field.pad_x + span.x,
                y: bounds.y,
                width: span.width.max(1.0),
                height: bounds.height,
            },
            None => bounds,
        }
    }
}

impl<M: Clone> VarHover<'_, M> {
    fn widgets(&self) -> Vec<&dyn Widget<M, iced::Theme, iced::Renderer>> {
        std::iter::once(&self.content)
            .chain(self.card.as_ref().map(|card| &card.panel))
            .map(Element::as_widget)
            .collect()
    }

    fn font(&self, renderer: &iced::Renderer) -> Font {
        self.field.font.unwrap_or_else(|| renderer.default_font())
    }
}

impl<M: Clone> Widget<M, iced::Theme, iced::Renderer> for VarHover<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.widgets().into_iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.widgets());
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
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
        if self.card.is_some() {
            return;
        }
        let font = self.font(renderer);
        let state = tree.state.downcast_mut::<State>();
        let now = match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                state.suppressed = true;
                return;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => Instant::now(),
            Event::Window(window::Event::RedrawRequested(now)) if state.since.is_some() && !state.shown => *now,
            _ => return,
        };
        let bounds = layout.bounds();
        let hit = cursor
            .position_over(bounds)
            .and_then(|at| state.hit(&self.field, font, bounds, at));
        match hit {
            None => {
                state.hovered = None;
                state.since = None;
                state.shown = false;
                state.suppressed = false;
            }
            Some((index, _)) if state.hovered != Some(index) => {
                state.hovered = Some(index);
                state.since = Some(now);
                state.shown = false;
                state.suppressed = false;
                shell.request_redraw_at(now + DWELL);
            }
            Some((index, name)) => {
                let rested = state.since.is_some_and(|since| now >= since + DWELL);
                if !state.shown && !state.suppressed && rested {
                    state.shown = true;
                    state.anchor_span = Some(index);
                    state.left_at = None;
                    state.closing = false;
                    shell.publish((self.on_open)(name));
                } else if !state.shown && !state.suppressed {
                    if let Some(since) = state.since {
                        shell.request_redraw_at(since + DWELL);
                    }
                }
            }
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
        self.content
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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
        self.content
            .as_widget()
            .draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, iced::Theme, iced::Renderer>> {
        let font = self.font(renderer);
        let Tree { state, children, .. } = tree;
        let state = state.downcast_mut::<State>();
        let (content_tree, rest) = children.split_first_mut()?;
        let inner = self
            .content
            .as_widget_mut()
            .overlay(content_tree, layout, renderer, viewport, translation);
        let card = match (self.card.as_mut(), rest.first_mut()) {
            (Some(card), Some(card_tree)) => {
                let anchor = state.anchor(&self.field, font, layout.bounds() + translation, card.name);
                Some(overlay::Element::new(Box::new(CardOverlay {
                    panel: &mut card.panel,
                    tree: card_tree,
                    state,
                    anchor,
                    pinned: card.pinned,
                    on_close: self.on_close.clone(),
                })))
            }
            _ => None,
        };
        match (inner, card) {
            (None, None) => None,
            (Some(one), None) | (None, Some(one)) => Some(one),
            (Some(a), Some(b)) => Some(overlay::Group::with_children(vec![a, b]).overlay()),
        }
    }
}

struct CardOverlay<'a, 'b, M> {
    panel: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    state: &'b mut State,
    anchor: Rectangle,
    pinned: bool,
    on_close: M,
}

impl<M: Clone> overlay::Overlay<M, iced::Theme, iced::Renderer> for CardOverlay<'_, '_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let limits = layout::Limits::new(Size::ZERO, bounds);
        let node = self.panel.as_widget_mut().layout(self.tree, renderer, &limits);
        let at = place(self.anchor, node.size(), Align::Start, bounds);
        node.move_to(at)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        self.panel
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
        self.panel.as_widget_mut().operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        self.panel
            .as_widget_mut()
            .update(self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds);
        let inside = cursor.is_over(bounds) || cursor.is_over(self.anchor);
        let now = match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !inside => {
                self.close(shell);
                return;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => {
                self.close(shell);
                shell.capture_event();
                return;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => Instant::now(),
            Event::Window(window::Event::RedrawRequested(now)) if self.state.left_at.is_some() => *now,
            _ => return,
        };
        if inside || self.pinned {
            self.state.left_at = None;
            return;
        }
        match self.state.left_at {
            None => {
                self.state.left_at = Some(now);
                shell.request_redraw_at(now + GRACE);
            }
            Some(left) if now >= left + GRACE => self.close(shell),
            Some(left) => shell.request_redraw_at(left + GRACE),
        }
    }

    fn mouse_interaction(&self, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &iced::Renderer) -> mouse::Interaction {
        let bounds = layout.bounds();
        self.panel
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &bounds, renderer)
    }
}

impl<M: Clone> CardOverlay<'_, '_, M> {
    fn close(&mut self, shell: &mut Shell<'_, M>) {
        if !self.state.closing {
            self.state.closing = true;
            self.state.left_at = None;
            shell.publish(self.on_close.clone());
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VariableColors {
    pub defined: Vec<String>,
    pub known: iced::Color,
    pub unknown: iced::Color,
}

pub struct VariableHighlighter {
    colors: VariableColors,
    line: usize,
}

impl text::Highlighter for VariableHighlighter {
    type Settings = VariableColors;
    type Highlight = iced::Color;
    type Iterator<'a> = std::vec::IntoIter<(std::ops::Range<usize>, iced::Color)>;

    fn new(settings: &Self::Settings) -> Self {
        Self { colors: settings.clone(), line: 0 }
    }

    fn update(&mut self, new_settings: &Self::Settings) {
        self.colors.clone_from(new_settings);
        self.line = 0;
    }

    fn change_line(&mut self, line: usize) {
        self.line = self.line.min(line);
    }

    fn highlight_line(&mut self, line: &str) -> Self::Iterator<'_> {
        self.line += 1;
        rustman_core::template::variable_spans(line)
            .into_iter()
            .map(|(range, name)| {
                let known = rustman_core::dynamic::is_dynamic(&name) || self.colors.defined.contains(&name);
                (range, if known { self.colors.known } else { self.colors.unknown })
            })
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

pub fn variable_format(color: &iced::Color, _theme: &iced::Theme) -> text::highlighter::Format<Font> {
    text::highlighter::Format { color: Some(*color), font: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_split_text_around_each_variable() {
        let parts = segments("{{base}}/users/{{ id }}?x=1");
        let seen: Vec<(&str, Option<&str>)> = parts.iter().map(|(t, n)| (*t, n.as_deref())).collect();
        assert_eq!(
            seen,
            [("{{base}}", Some("base")), ("/users/", None), ("{{ id }}", Some("id")), ("?x=1", None)]
        );
        assert!(segments("").is_empty());
        assert_eq!(segments("plain").len(), 1);
    }

    #[test]
    fn the_pointer_finds_the_variable_under_it_and_not_past_the_text() {
        let field = FieldText { value: "{{base}}/users", font: None, size: 14.0, pad_x: 10.0, scrolls: true };
        let mut state = State::default();
        let bounds = Rectangle::new(Point::new(100.0, 20.0), Size::new(400.0, 28.0));
        let at = |x: f32| Point::new(bounds.x + field.pad_x + x, bounds.y + 14.0);
        assert_eq!(state.hit(&field, Font::MONOSPACE, bounds, at(4.0)), Some((0, "base".to_owned())));
        let width = state.shaped.as_ref().unwrap().paragraph.min_width();
        assert_eq!(state.hit(&field, Font::MONOSPACE, bounds, at(width - 2.0)), None, "plain text");
        assert_eq!(state.hit(&field, Font::MONOSPACE, bounds, at(width + 40.0)), None, "past the end");
        let anchor = state.anchor(&field, Font::MONOSPACE, bounds, "base");
        assert!(anchor.x >= bounds.x + field.pad_x && anchor.width > 0.0 && anchor.width < width);
        let narrow = Rectangle::new(bounds.position(), Size::new(30.0, 28.0));
        assert_eq!(state.hit(&field, Font::MONOSPACE, narrow, at(4.0)), None, "a scrolled field is skipped");
    }

    #[test]
    fn the_highlighter_marks_defined_and_undefined_variables() {
        use iced::advanced::text::Highlighter as _;
        let (known, unknown) = (iced::Color::BLACK, iced::Color::WHITE);
        let mut highlighter = VariableHighlighter::new(&VariableColors { defined: vec!["base".to_owned()], known, unknown });
        let marks: Vec<_> = highlighter.highlight_line("{{base}}/{{missing}}/{{$guid}}").collect();
        assert_eq!(marks, [(0..8, known), (9..20, unknown), (21..30, known)]);
        assert_eq!(highlighter.current_line(), 1);
    }
}
