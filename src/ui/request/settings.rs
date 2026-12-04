//! The request's own Settings tab: options that change how this one request
//! is sent.

use iced::widget::{Space, checkbox, column, row, text, text_input};
use iced::{Alignment, Element, Length};

use crate::message::{Message, RequestMsg};
use crate::state::tabs::RequestTabState;
use crate::ui::components::{Surface, field};
use crate::ui::theme::{SPACE_LG, SPACE_MD, SPACE_XS, TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM};

const TIMEOUT_WIDTH: f32 = 140.0;

pub fn view<'a>(tab: &'a RequestTabState, global_ms: u64, t: &'a Tokens) -> Element<'a, Message> {
    let input = text_input(&global_ms.to_string(), &tab.timeout_text)
        .on_input(|text| Message::Request(RequestMsg::TimeoutChanged(text)))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(TIMEOUT_WIDTH)
        .style(move |_, s| field::field_on(t, s, Surface::Canvas));
    let hint = match (tab.timeout_text.trim().is_empty(), tab.timeout_ms()) {
        (true, _) => format!("Empty uses the global timeout, {global_ms} ms (Settings, General)."),
        (false, Some(ms)) if ms >= 1000 => format!("This request waits up to {ms} ms."),
        (false, _) => format!("Not a number of at least 1000, so the global {global_ms} ms is used."),
    };
    column![
        row![
            text("Timeout (ms)").size(TEXT_MD).font(UI_FONT_MEDIUM).color(t.text),
            Space::new().width(Length::Fill),
            input,
        ]
        .align_y(Alignment::Center),
        text(hint).size(TEXT_SM).color(t.text_muted),
        Space::new().height(SPACE_MD),
        checkbox(tab.follow_redirects.unwrap_or(true))
            .label("Follow redirects")
            .on_toggle(|follow| Message::Request(RequestMsg::FollowRedirectsToggled(follow)))
            .size(TEXT_MD)
            .text_size(TEXT_MD)
            .style(move |_, status| crate::ui::components::kv_table::checkbox_style(t, status)),
        text("Off returns a 3xx response as it is, with its Location header.")
            .size(TEXT_SM)
            .color(t.text_muted),
    ]
    .spacing(SPACE_XS)
    .padding(SPACE_LG)
    .into()
}
