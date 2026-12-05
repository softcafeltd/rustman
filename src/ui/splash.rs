use std::time::Duration;

use iced::time::Instant;
use iced::widget::{column, container, mouse_area, svg, text};
use iced::{Alignment, Background, Color, Element, Length};

use crate::message::{AppMsg, Message};
use crate::ui::animation::{ease_out_cubic, lerp};
use crate::ui::theme::{
    LINE_LG, LINE_SM, SPACE_LG, SPACE_XS, TEXT_SM, Tokens, UI_FONT_MEDIUM, line,
};

const LOGO: &[u8] = include_bytes!("../../public/rustman-logo.svg");
const LOGO_SIZE: f32 = 64.0;
const TITLE_SIZE: f32 = 22.0;
const ENTER: Duration = Duration::from_millis(350);
const HOLD_UNTIL: Duration = Duration::from_millis(950);
pub const TOTAL: Duration = Duration::from_millis(1200);
const GLOW_BLUR: f32 = 64.0;
const GLOW_ALPHA: f32 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Splash {
    Waiting,
    Running(Instant),
    Done,
}

impl Splash {
    pub fn active(self) -> bool {
        self != Splash::Done
    }

    pub fn advance(self, now: Instant) -> Splash {
        match self {
            Splash::Waiting => Splash::Running(now),
            Splash::Running(start) if now.saturating_duration_since(start) >= TOTAL => Splash::Done,
            other => other,
        }
    }

    fn elapsed(self) -> Duration {
        match self {
            Splash::Running(start) => start.elapsed(),
            Splash::Waiting => Duration::ZERO,
            Splash::Done => TOTAL,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub scale: f32,
    pub content: f32,
    pub backdrop: f32,
}

pub fn frame(elapsed: Duration) -> Frame {
    if elapsed < ENTER {
        let p = ease_out_cubic(elapsed.as_secs_f32() / ENTER.as_secs_f32());
        return Frame {
            scale: lerp(0.92, 1.0, p),
            content: p,
            backdrop: 1.0,
        };
    }
    if elapsed < HOLD_UNTIL {
        return Frame {
            scale: 1.0,
            content: 1.0,
            backdrop: 1.0,
        };
    }
    let exit = (TOTAL - HOLD_UNTIL).as_secs_f32();
    let p = ease_out_cubic(((elapsed - HOLD_UNTIL).as_secs_f32() / exit).min(1.0));
    Frame {
        scale: lerp(1.0, 1.03, p),
        content: 1.0 - p,
        backdrop: 1.0 - p,
    }
}

pub fn view<'a>(splash: Splash, t: &Tokens) -> Element<'a, Message> {
    let f = frame(splash.elapsed());
    let fade = |c: Color, amount: f32| Color {
        a: c.a * amount,
        ..c
    };
    let logo = LOGO_SIZE * f.scale;
    let glow = t.accent;
    let content = column![
        container(
            svg(svg::Handle::from_memory(LOGO))
                .width(logo)
                .height(logo)
                .opacity(f.content)
        )
        .style(move |_| container::Style {
            border: iced::Border {
                radius: (logo / 4.0).into(),
                ..iced::Border::default()
            },
            shadow: iced::Shadow {
                color: fade(glow, GLOW_ALPHA * f.content),
                offset: iced::Vector::ZERO,
                blur_radius: GLOW_BLUR * f.scale,
            },
            ..container::Style::default()
        }),
        text("Rustman")
            .size(TITLE_SIZE * f.scale)
            .line_height(line(LINE_LG * f.scale))
            .font(UI_FONT_MEDIUM)
            .color(fade(t.text, f.content)),
        text(concat!("Version ", env!("CARGO_PKG_VERSION")))
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .color(fade(t.text_muted, f.content)),
    ]
    .spacing(SPACE_XS)
    .padding(SPACE_LG)
    .align_x(Alignment::Center);
    let backdrop = fade(t.canvas, f.backdrop);
    mouse_area(
        container(content)
            .center(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(backdrop)),
                ..container::Style::default()
            }),
    )
    .on_press(Message::App(AppMsg::SplashSkipped))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn choreography_scales_in_holds_then_fades_out() {
        let start = frame(Duration::ZERO);
        assert_eq!(
            start,
            Frame {
                scale: 0.92,
                content: 0.0,
                backdrop: 1.0
            }
        );
        assert_eq!(
            frame(600 * MS),
            Frame {
                scale: 1.0,
                content: 1.0,
                backdrop: 1.0
            }
        );
        let end = frame(TOTAL);
        assert!((end.scale - 1.03).abs() < 1e-6);
        assert_eq!(end.content, 0.0);
        assert_eq!(end.backdrop, 0.0);
        assert_eq!(frame(TOTAL * 3), end, "clamped past the end");
    }

    #[test]
    fn splash_starts_on_the_first_frame_and_finishes() {
        let now = Instant::now();
        let running = Splash::Waiting.advance(now);
        assert_eq!(running, Splash::Running(now));
        assert_eq!(running.advance(now + 900 * MS), running);
        assert_eq!(running.advance(now + TOTAL), Splash::Done);
        assert!(!Splash::Done.active());
    }
}
