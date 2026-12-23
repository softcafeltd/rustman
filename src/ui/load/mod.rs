mod chart;
mod past_runs;
mod results;
mod setup;

use iced::widget::{Space, column, container, responsive, row, text};
use iced::{Alignment, Border, Element, Length, border};

use crate::app::AppState;
use crate::message::{LoadMsg, Message};
use crate::state::load::LoadState;
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::menu::panel_style;
use crate::ui::components::{hairline, scroll, tooltip, vhairline};
use crate::ui::icons;
use crate::ui::theme::{
    HAIRLINE, LINE_LG, RADIUS_LG, SPACE_2XL, SPACE_XL, SPACE_XS, TEXT_SM, TEXT_XL, Tokens,
    UI_FONT_MEDIUM, line,
};

const WIDTH: f32 = 1160.0;
const HEIGHT: f32 = 760.0;
const SETUP_WIDTH: f32 = 304.0;
pub const RUN_ID: &str = "load-test-run";
const SIDE_BY_SIDE_FROM: f32 = 820.0;

fn send(msg: LoadMsg) -> Message {
    Message::Load(msg)
}

fn when(started_at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(started_at).map_or_else(String::new, |at| {
        at.with_timezone(&chrono::Local)
            .format("%b %-d, %H:%M")
            .to_string()
    })
}

fn micros(us: u64) -> String {
    if us < 1_000 {
        format!("{us} µs")
    } else if us < 1_000_000 {
        format!("{:.1} ms", us as f64 / 1_000.0)
    } else {
        format!("{:.2} s", us as f64 / 1_000_000.0)
    }
}

fn seconds(ms: u64) -> String {
    if ms.is_multiple_of(1_000) {
        format!("{} s", ms / 1_000)
    } else {
        format!("{:.1} s", ms as f64 / 1_000.0)
    }
}

fn counted(count: u64, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

pub fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(load) = &state.load else {
        return Space::new().into();
    };
    let card = container(responsive(move |size| {
        if size.width >= SIDE_BY_SIDE_FROM {
            side_by_side(state, load, t)
        } else {
            stacked(state, load, t)
        }
    }))
    .padding(HAIRLINE)
    .width(Length::Fill)
    .max_width(WIDTH)
    .height(Length::Fill)
    .max_height(HEIGHT)
    .style(move |_| panel_style(t));
    crate::ui::widgets::overlay::modal_layer(card, send(LoadMsg::Closed), t.scrim, move |card| {
        container(card)
            .center(Length::Fill)
            .padding(SPACE_2XL)
            .into()
    })
}

fn title<'a>(load: &'a LoadState, t: &'static Tokens) -> Element<'a, Message> {
    column![
        text("Load test")
            .size(TEXT_XL)
            .line_height(line(LINE_LG))
            .font(UI_FONT_MEDIUM)
            .color(t.text),
        text(load.title.as_str())
            .size(TEXT_SM)
            .color(t.on_raised.text_muted),
    ]
    .spacing(SPACE_XS)
    .into()
}

fn close<'a>(t: &'static Tokens) -> Element<'a, Message> {
    let button = icon_button(t, icons::close(), IconSize::Medium).on_press(send(LoadMsg::Closed));
    tooltip::tooltip(t, button, "Close", Some("Esc".to_owned()))
}

fn side_by_side<'a>(
    state: &'a AppState,
    load: &'a LoadState,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let left = container(
        column![
            container(title(load, t)).padding([SPACE_XL, SPACE_XL]),
            scroll::vertical(
                t,
                container(setup::fields(state, load, t)).padding([0.0, SPACE_XL])
            )
            .height(Length::Fill),
            container(setup::action(state, load, t)).padding(SPACE_XL),
        ]
        .height(Length::Fill),
    )
    .width(SETUP_WIDTH)
    .style(move |_| container::Style {
        background: Some(setup::panel_fill(t).into()),
        border: Border {
            radius: border::left(RADIUS_LG - HAIRLINE),
            ..Border::default()
        },
        ..container::Style::default()
    });
    let right = column![
        container(
            row![results::headline(load, t), close(t)]
                .spacing(SPACE_XL)
                .align_y(Alignment::Start)
        )
        .padding([SPACE_XL, SPACE_2XL]),
        scroll::vertical(
            t,
            container(results::body(load, t, false)).padding(iced::Padding {
                top: 0.0,
                right: SPACE_2XL,
                bottom: SPACE_2XL,
                left: SPACE_2XL,
            })
        )
        .height(Length::Fill),
    ]
    .width(Length::Fill);
    row![left, vhairline(t), right].into()
}

fn stacked<'a>(
    state: &'a AppState,
    load: &'a LoadState,
    t: &'static Tokens,
) -> Element<'a, Message> {
    let head = row![title(load, t), Space::new().width(Length::Fill), close(t)];
    let body = column![
        setup::fields(state, load, t),
        setup::action(state, load, t),
        hairline(t),
        results::headline(load, t),
        results::body(load, t, true),
    ]
    .spacing(SPACE_XL);
    column![
        container(head).padding(SPACE_XL),
        scroll::vertical(
            t,
            container(body).padding(iced::Padding {
                top: 0.0,
                ..iced::Padding::new(SPACE_XL)
            })
        )
        .height(Length::Fill),
    ]
    .into()
}
