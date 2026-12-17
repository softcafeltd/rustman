use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use iced::advanced::text::{self, Paragraph as _, Renderer as _, Span};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer,
};
use iced::time::Instant;
use iced::{
    Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Vector, keyboard, window,
};

use crate::ui::components::menu::{Align, place};

const MASK: char = '\u{2022}';
const DWELL: Duration = Duration::from_millis(350);
const GRACE: Duration = Duration::from_millis(300);

type Paragraph = <iced::Renderer as text::Renderer>::Paragraph;

pub type Overdraw = Rc<Cell<bool>>;

#[derive(Debug, Clone)]
pub struct FieldText<'a> {
    pub value: &'a str,
    pub font: Option<Font>,
    pub size: f32,
    pub pad_x: f32,
    pub scrolls: bool,
    pub masked: bool,
    pub text_color: Color,
    pub overdraw: Option<Overdraw>,
    pub colors: Option<Rc<VariableColors>>,
}

pub struct Locator<'a> {
    pub hit: Box<dyn Fn(Point) -> Option<(usize, String)> + 'a>,
    pub anchor: Box<dyn Fn(usize, &str) -> Option<Rectangle> + 'a>,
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
        locator: None,
        on_open: Box::new(on_open),
        card,
        on_close,
    })
}

pub fn var_hover_at<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    locator: Locator<'a>,
    on_open: impl Fn(String) -> M + 'a,
    card: Option<Card<'a, M>>,
    on_close: M,
) -> Element<'a, M> {
    let field = FieldText {
        value: "",
        font: None,
        size: 0.0,
        pad_x: 0.0,
        scrolls: false,
        masked: false,
        text_color: Color::BLACK,
        overdraw: None,
        colors: None,
    };
    Element::new(VarHover {
        content: content.into(),
        field,
        locator: Some(locator),
        on_open: Box::new(on_open),
        card,
        on_close,
    })
}

struct VarHover<'a, M> {
    content: Element<'a, M>,
    field: FieldText<'a>,
    locator: Option<Locator<'a>>,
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
    colors: Option<Rc<VariableColors>>,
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
        let stale = self.shaped.as_ref().is_none_or(|s| {
            s.text != field.value
                || s.size != field.size
                || s.font != font
                || s.colors != field.colors
        });
        if stale {
            let parts = segments(field.value);
            let shown: Vec<String> = parts
                .iter()
                .map(|(part, _)| {
                    if field.masked {
                        MASK.to_string().repeat(part.chars().count())
                    } else {
                        (*part).to_owned()
                    }
                })
                .collect();
            let spans: Vec<Span<'_, (), Font>> = shown
                .iter()
                .zip(&parts)
                .map(|(shown, (_, name))| {
                    let span = Span::new(shown.as_str());
                    match (&field.colors, name) {
                        (Some(colors), Some(name)) => span.color(colors.color_of(name)),
                        (Some(_), None) => span.color(field.text_color),
                        (None, _) => span,
                    }
                })
                .collect();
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
                colors: field.colors.clone(),
            });
            self.hovered = None;
            self.anchor_span = None;
        }
        self.shaped.as_ref().expect("shaped above")
    }

    fn hit(
        &mut self,
        field: &FieldText<'_>,
        font: Font,
        bounds: Rectangle,
        at: Point,
    ) -> Option<(usize, String)> {
        let shaped = self.shape(field, font);
        if field.scrolls && shaped.paragraph.min_width() > bounds.width - 2.0 * field.pad_x {
            return None;
        }
        let local = Point::new(
            at.x - bounds.x - field.pad_x,
            shaped.paragraph.min_height() / 2.0,
        );
        let index = shaped.paragraph.hit_span(local)?;
        let name = shaped.names.get(index)?.clone()?;
        Some((index, name))
    }

    fn wants_overdraw(&self, field: &FieldText<'_>, bounds: Rectangle) -> bool {
        let Some(shaped) = self
            .shaped
            .as_ref()
            .filter(|s| s.text == field.value && s.colors.is_some())
        else {
            return false;
        };
        let fits =
            !field.scrolls || shaped.paragraph.min_width() <= bounds.width - 2.0 * field.pad_x;
        fits && shaped.names.iter().any(Option::is_some)
    }

    fn anchor(
        &mut self,
        field: &FieldText<'_>,
        font: Font,
        bounds: Rectangle,
        name: &str,
    ) -> Rectangle {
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

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        if let (Some(_), Some(overdraw)) = (&self.field.colors, &self.field.overdraw) {
            let font = self.font(renderer);
            let state = tree.state.downcast_mut::<State>();
            state.shape(&self.field, font);
            overdraw.set(state.wants_overdraw(&self.field, node.bounds()));
        }
        node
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
            Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                state.suppressed = true;
                return;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => Instant::now(),
            Event::Window(window::Event::RedrawRequested(now))
                if state.since.is_some() && !state.shown =>
            {
                *now
            }
            _ => return,
        };
        let bounds = layout.bounds();
        let hit = cursor
            .position_over(bounds)
            .and_then(|at| match &self.locator {
                Some(locator) => (locator.hit)(Point::new(at.x - bounds.x, at.y - bounds.y)),
                None => state.hit(&self.field, font, bounds, at),
            });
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if self
            .field
            .overdraw
            .as_ref()
            .is_some_and(|overdraw| overdraw.get())
            && let Some(shaped) = tree
                .state
                .downcast_ref::<State>()
                .shaped
                .as_ref()
                .filter(|s| s.text == self.field.value)
        {
            let bounds = layout.bounds();
            let top = bounds.y + (bounds.height - shaped.paragraph.min_height()) / 2.0;
            let at = Point::new(bounds.x + self.field.pad_x, top);
            renderer.with_layer(bounds, |renderer| {
                renderer.fill_paragraph(&shaped.paragraph, at, self.field.text_color, bounds);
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
        let font = self.font(renderer);
        let Tree {
            state, children, ..
        } = tree;
        let state = state.downcast_mut::<State>();
        let (content_tree, rest) = children.split_first_mut()?;
        let inner = self.content.as_widget_mut().overlay(
            content_tree,
            layout,
            renderer,
            viewport,
            translation,
        );
        let card = match (self.card.as_mut(), rest.first_mut()) {
            (Some(card), Some(card_tree)) => {
                let bounds = layout.bounds() + translation;
                let anchor = match &self.locator {
                    Some(locator) => state
                        .anchor_span
                        .and_then(|key| (locator.anchor)(key, card.name))
                        .map_or(bounds, |rect| Rectangle {
                            x: bounds.x + rect.x,
                            y: bounds.y + rect.y,
                            ..rect
                        }),
                    None => state.anchor(&self.field, font, bounds, card.name),
                };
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
        let node = self
            .panel
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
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

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.panel
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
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
        self.panel.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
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
            Event::Window(window::Event::RedrawRequested(now)) if self.state.left_at.is_some() => {
                *now
            }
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

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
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
    pub defined: HashSet<String>,
    pub known: iced::Color,
    pub unknown: iced::Color,
}

impl VariableColors {
    pub fn is_known(&self, name: &str) -> bool {
        rustman_core::dynamic::is_dynamic(name) || self.defined.contains(name)
    }

    pub fn revision(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let names = self
            .defined
            .iter()
            .map(|name| {
                let mut hasher = DefaultHasher::new();
                name.hash(&mut hasher);
                hasher.finish()
            })
            .fold(0u64, |all, one| all ^ one);
        let mut hasher = DefaultHasher::new();
        names.hash(&mut hasher);
        for color in [self.known, self.unknown] {
            color.into_rgba8().hash(&mut hasher);
        }
        hasher.finish()
    }

    pub fn color_of(&self, name: &str) -> Color {
        if self.is_known(name) {
            self.known
        } else {
            self.unknown
        }
    }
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
        Self {
            colors: settings.clone(),
            line: 0,
        }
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
                let color = self.colors.color_of(&name);
                (range, color)
            })
            .collect::<Vec<_>>()
            .into_iter()
    }

    fn current_line(&self) -> usize {
        self.line
    }
}

pub fn variable_format(
    color: &iced::Color,
    _theme: &iced::Theme,
) -> text::highlighter::Format<Font> {
    text::highlighter::Format {
        color: Some(*color),
        font: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_split_text_around_each_variable() {
        let parts = segments("{{base}}/users/{{ id }}?x=1");
        let seen: Vec<(&str, Option<&str>)> =
            parts.iter().map(|(t, n)| (*t, n.as_deref())).collect();
        assert_eq!(
            seen,
            [
                ("{{base}}", Some("base")),
                ("/users/", None),
                ("{{ id }}", Some("id")),
                ("?x=1", None)
            ]
        );
        assert!(segments("").is_empty());
        assert_eq!(segments("plain").len(), 1);
    }

    #[test]
    fn the_pointer_finds_the_variable_under_it_and_not_past_the_text() {
        let field = FieldText {
            value: "{{base}}/users",
            font: None,
            size: 14.0,
            pad_x: 10.0,
            scrolls: true,
            masked: false,
            text_color: Color::BLACK,
            overdraw: None,
            colors: None,
        };
        let mut state = State::default();
        let bounds = Rectangle::new(Point::new(100.0, 20.0), Size::new(400.0, 28.0));
        let at = |x: f32| Point::new(bounds.x + field.pad_x + x, bounds.y + 14.0);
        assert_eq!(
            state.hit(&field, Font::MONOSPACE, bounds, at(4.0)),
            Some((0, "base".to_owned()))
        );
        let width = state.shaped.as_ref().unwrap().paragraph.min_width();
        assert_eq!(
            state.hit(&field, Font::MONOSPACE, bounds, at(width - 2.0)),
            None,
            "plain text"
        );
        assert_eq!(
            state.hit(&field, Font::MONOSPACE, bounds, at(width + 40.0)),
            None,
            "past the end"
        );
        let anchor = state.anchor(&field, Font::MONOSPACE, bounds, "base");
        assert!(anchor.x >= bounds.x + field.pad_x && anchor.width > 0.0 && anchor.width < width);
        let narrow = Rectangle::new(bounds.position(), Size::new(30.0, 28.0));
        assert_eq!(
            state.hit(&field, Font::MONOSPACE, narrow, at(4.0)),
            None,
            "a scrolled field is skipped"
        );
    }

    #[test]
    fn a_field_draws_its_own_text_only_with_colours_a_variable_and_room() {
        let colors = Rc::new(VariableColors {
            defined: HashSet::new(),
            known: Color::BLACK,
            unknown: Color::WHITE,
        });
        let field = |value: &'static str| FieldText {
            value,
            font: None,
            size: 14.0,
            pad_x: 10.0,
            scrolls: true,
            masked: false,
            text_color: Color::BLACK,
            overdraw: None,
            colors: Some(colors.clone()),
        };
        let bounds = Rectangle::new(Point::new(5.0, 20.0), Size::new(400.0, 28.0));
        let mut state = State::default();
        let with_variable = field("a {{x}} b");
        assert!(
            !state.wants_overdraw(&with_variable, bounds),
            "not shaped yet"
        );
        state.shape(&with_variable, Font::MONOSPACE);
        assert!(state.wants_overdraw(&with_variable, bounds));
        let narrow = Rectangle::new(bounds.position(), Size::new(30.0, 28.0));
        assert!(
            !state.wants_overdraw(&with_variable, narrow),
            "scrolled text stays with the input"
        );
        let plain = field("no variable");
        state.shape(&plain, Font::MONOSPACE);
        assert!(!state.wants_overdraw(&plain, bounds));
        let uncoloured = FieldText {
            colors: None,
            ..field("{{x}}")
        };
        state.shape(&uncoloured, Font::MONOSPACE);
        assert!(!state.wants_overdraw(&uncoloured, bounds));
    }

    #[test]
    fn a_masked_field_is_hit_tested_on_its_dots() {
        let field = FieldText {
            value: "{{pw}}",
            font: None,
            size: 14.0,
            pad_x: 10.0,
            scrolls: true,
            masked: true,
            text_color: Color::BLACK,
            overdraw: None,
            colors: None,
        };
        let mut state = State::default();
        let bounds = Rectangle::new(Point::new(0.0, 0.0), Size::new(400.0, 28.0));
        assert_eq!(
            state.hit(&field, Font::DEFAULT, bounds, Point::new(12.0, 14.0)),
            Some((0, "pw".to_owned()))
        );
        let width = state.shaped.as_ref().unwrap().paragraph.min_width();
        let plain = FieldText {
            masked: false,
            ..field.clone()
        };
        let mut plain_state = State::default();
        plain_state.hit(&plain, Font::DEFAULT, bounds, Point::new(12.0, 14.0));
        assert_ne!(
            width,
            plain_state.shaped.as_ref().unwrap().paragraph.min_width()
        );
    }

    #[test]
    fn the_highlighter_marks_defined_and_undefined_variables() {
        use iced::advanced::text::Highlighter as _;
        let (known, unknown) = (iced::Color::BLACK, iced::Color::WHITE);
        let mut highlighter = VariableHighlighter::new(&VariableColors {
            defined: HashSet::from(["base".to_owned()]),
            known,
            unknown,
        });
        let marks: Vec<_> = highlighter
            .highlight_line("{{base}}/{{missing}}/{{$guid}}")
            .collect();
        assert_eq!(marks, [(0..8, known), (9..20, unknown), (21..30, known)]);
        assert_eq!(highlighter.current_line(), 1);
    }
}
