//! The window drawn in software, with the widget state it keeps between
//! frames: for tests of what only shows once it is laid out.

use std::borrow::Cow;
use std::path::Path;
use std::time::{Duration, Instant};

use iced::advanced::graphics::text::font_system;
use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::Id;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::{Color, Event, Pixels, Point, Rectangle, Size, Task, Vector, mouse, window};
use iced_runtime::user_interface::{Cache, UserInterface};

use crate::app::AppState;
use crate::message::Message;

const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/lucide.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/NotoSans-Regular.ttf"),
    include_bytes!("../assets/fonts/NotoSans-Medium.ttf"),
];
const SIZE: Size = Size::new(1280.0, 800.0);
/// Longer than any entrance animation.
const SETTLED: Duration = Duration::from_secs(2);

type Ui<'a> = UserInterface<'a, Message, iced::Theme, iced::Renderer>;

pub struct TestWindow {
    renderer: iced::Renderer,
    cache: Option<Cache>,
    size: Size,
}

impl TestWindow {
    pub fn new() -> Self {
        Self::sized(SIZE)
    }

    pub fn sized(size: Size) -> Self {
        let mut fonts = font_system().write().unwrap();
        for bytes in FONTS {
            fonts.load_font(Cow::Borrowed(bytes));
        }
        drop(fonts);
        let renderer = iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            crate::ui::theme::UI_FONT,
            Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("software renderer");
        Self {
            renderer,
            cache: None,
            size,
        }
    }

    /// Lays the window out, lets its animations end, and returns what its
    /// widgets published.
    fn with<T>(
        &mut self,
        state: &AppState,
        work: impl FnOnce(&mut Ui<'_>, &mut iced::Renderer) -> T,
    ) -> (T, Vec<Message>) {
        let mut ui = UserInterface::build(
            crate::ui::layout::view(state),
            self.size,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let done = work(&mut ui, &mut self.renderer);
        let mut messages = Vec::new();
        let now = Instant::now();
        for at in [now, now + SETTLED, now + 2 * SETTLED] {
            let _ = ui.update(
                &[Event::Window(window::Event::RedrawRequested(at))],
                mouse::Cursor::Unavailable,
                &mut self.renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
        }
        self.cache = Some(ui.into_cache());
        (done, messages)
    }

    /// Runs the widget operations of `task`, and returns what the widgets
    /// published after it.
    pub fn run(&mut self, state: &AppState, task: Task<Message>) -> Vec<Message> {
        use futures_util::StreamExt as _;

        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return Vec::new();
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        self.with(state, |ui, renderer| {
            runtime.block_on(async {
                while let Some(action) = stream.next().await {
                    if let iced_runtime::Action::Widget(mut operation) = action {
                        while let Outcome::Chain(next) = {
                            ui.operate(renderer, operation.as_mut());
                            operation.finish()
                        } {
                            operation = next;
                        }
                    }
                }
            });
        })
        .1
    }

    /// How far the list `id` is scrolled down.
    pub fn scroll_offset(&mut self, state: &AppState, id: &'static str) -> Option<f32> {
        let mut offset = OffsetOf {
            id: Id::new(id),
            offset: None,
        };
        self.with(state, |ui, renderer| ui.operate(renderer, &mut offset));
        offset.offset
    }

    /// Hands `events` to the window with the pointer at `at`, and returns what
    /// its widgets published.
    pub fn input(&mut self, state: &AppState, at: Point, events: &[Event]) -> Vec<Message> {
        let mut published = Vec::new();
        self.with(state, |ui, renderer| {
            let _ = ui.update(
                events,
                mouse::Cursor::Available(at),
                renderer,
                &mut iced::advanced::clipboard::Null,
                &mut published,
            );
        });
        published
    }

    /// Where the container `id` is in the window.
    pub fn bounds_of(&mut self, state: &AppState, id: &'static str) -> Option<Rectangle> {
        let mut bounds = BoundsOf {
            id: Id::new(id),
            bounds: None,
        };
        self.with(state, |ui, renderer| ui.operate(renderer, &mut bounds));
        bounds.bounds
    }

    /// Saves the window as `RM_BENCH_SHOTS/<name>.png`, when that is set.
    pub fn save(&mut self, state: &AppState, name: &str) {
        let Ok(folder) = std::env::var("RM_BENCH_SHOTS") else {
            return;
        };
        let text_color = state.tokens().text;
        let theme = crate::ui::theme::Palette::iced_theme();
        self.with(state, |_, _| ());
        let mut ui = UserInterface::build(
            crate::ui::layout::view(state),
            self.size,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let _ = ui.update(
            &[Event::Window(window::Event::RedrawRequested(
                Instant::now() + 4 * SETTLED,
            ))],
            mouse::Cursor::Unavailable,
            &mut self.renderer,
            &mut iced::advanced::clipboard::Null,
            &mut Vec::new(),
        );
        ui.draw(
            &mut self.renderer,
            &theme,
            &Style { text_color },
            mouse::Cursor::Unavailable,
        );
        self.cache = Some(ui.into_cache());
        let pixels = self
            .renderer
            .screenshot(Size::new(1280, 800), 1.0, Color::BLACK);
        let path = Path::new(&folder).join(format!("{name}.png"));
        image::save_buffer(path, &pixels, 1280, 800, image::ColorType::Rgba8).unwrap();
    }
}

struct OffsetOf {
    id: Id,
    offset: Option<f32>,
}

impl Operation for OffsetOf {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.id) {
            self.offset = Some(translation.y);
        }
    }
}

struct BoundsOf {
    id: Id,
    bounds: Option<Rectangle>,
}

impl Operation for BoundsOf {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.id) {
            self.bounds = Some(bounds);
        }
    }
}
