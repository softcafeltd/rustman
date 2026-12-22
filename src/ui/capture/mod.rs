//! The capture view: what other programs send through the capture proxy,
//! and the exchange picked from the list.

mod detail;
mod hosts;
mod paused;
mod rules;
pub mod table;
mod toolbar;

use iced::widget::{Space, column, container, responsive, row, text};
use iced::{Alignment, Element, Length};

use crate::app::AppState;
use crate::message::{CaptureMsg, Message, SettingsMsg};
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::{hairline, vhairline};
use crate::ui::icons;
use crate::ui::settings::Page;
use crate::ui::theme::{
    ICON_MD, LINE_MD, LINE_SM, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_MD, TEXT_SM, Tokens,
    UI_FONT_MEDIUM, line,
};

pub(crate) const LIST_ID: &str = "captures";

/// Narrower than this, the detail goes under the list.
const SIDE_BY_SIDE_FROM: f32 = 900.0;
const EMPTY_WIDTH: f32 = 440.0;

pub fn view(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let panel = &state.capture;
    let mut above = column![];
    if panel.hosts_open {
        above = above.push(hosts::view(state, t)).push(hairline(t));
    }
    if panel.rules_open {
        above = above.push(rules::view(state, t)).push(hairline(t));
    }
    for notice in [problem(state, t), refused(state, t)].into_iter().flatten() {
        above = above.push(notice).push(hairline(t));
    }
    let body = if panel.buffer.is_empty() && panel.paused.is_empty() {
        empty(state, t)
    } else {
        captures(state, t)
    };
    column![toolbar::view(state, t), hairline(t), above, body]
        .height(Length::Fill)
        .into()
}

/// The list, always the first child so that it keeps its scroll position
/// when a detail opens or closes.
fn captures<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    responsive(move |size| {
        let list = container(table::view(state, t));
        let panel = &state.capture;
        let detail = match (panel.paused.first(), &panel.detail) {
            (Some(call), _) => Some(paused::view(t, call, panel.paused.len())),
            (None, Some(shown)) => Some(detail::view(state, t, shown)),
            (None, None) => None,
        };
        if size.width >= SIDE_BY_SIDE_FROM {
            let detail =
                detail.map(|detail| row![vhairline(t), detail].width(Length::FillPortion(2)));
            row![list.width(Length::FillPortion(3))].push(detail).into()
        } else {
            let detail =
                detail.map(|detail| column![hairline(t), detail].height(Length::FillPortion(1)));
            column![list.height(Length::FillPortion(1))]
                .push(detail)
                .into()
        }
    })
    .into()
}

fn problem<'a>(state: &'a AppState, t: &'static Tokens) -> Option<Element<'a, Message>> {
    let problem = state.capture.problem.as_deref()?;
    let settings = button(t, "Open Security settings", Variant::Ghost, Size::Compact)
        .on_press(Message::Settings(SettingsMsg::PageSelected(Page::Security)));
    let is_about_https = state.capture.settings.decrypts() && state.capture.authority.is_none();
    Some(notice(
        t,
        problem.to_owned(),
        is_about_https.then(|| settings.into()),
    ))
}

fn refused<'a>(state: &'a AppState, t: &'static Tokens) -> Option<Element<'a, Message>> {
    let refused = &state.capture.refused;
    if refused.is_empty() {
        return None;
    }
    let hosts: Vec<&str> = refused.keys().map(String::as_str).collect();
    let retry = button(t, "Try again", Variant::Ghost, Size::Compact)
        .on_press(Message::Capture(CaptureMsg::RefusedRetried));
    Some(notice(
        t,
        format!(
            "Not decrypted, because the program didn't accept Rustman's certificate: {}",
            hosts.join(", ")
        ),
        Some(retry.into()),
    ))
}

fn notice<'a>(
    t: &'static Tokens,
    message: String,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        row![
            icons::alert_triangle()
                .size(ICON_MD)
                .color(t.status.warning),
            text(message)
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .color(t.text)
                .width(Length::Fill),
        ]
        .push(action)
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    )
    .padding([SPACE_XS, SPACE_LG])
    .width(Length::Fill)
    .into()
}

fn empty<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    let (title, detail) = if state.capture.port().is_some() {
        (
            "Waiting for traffic",
            "Copy the proxy settings into a terminal and start the program from there, or set the address above as the program's HTTP proxy.",
        )
    } else {
        (
            "See what a program sends",
            "Start the proxy and point a program on this computer at it. Its calls are listed here, and any of them can be sent again, edited, or saved to a collection. Nothing is written to disk.",
        )
    };
    container(
        column![
            text(title)
                .size(TEXT_MD)
                .line_height(line(LINE_MD))
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            text(detail)
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .color(t.text_muted),
            Space::new().height(SPACE_XS),
        ]
        .spacing(SPACE_XS)
        .max_width(EMPTY_WIDTH),
    )
    .center(Length::Fill)
    .into()
}
