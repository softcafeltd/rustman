//! The request's own Settings tab: options that change how this one request
//! is sent.

use iced::widget::{Space, checkbox, column, row, text, text_input};
use iced::{Alignment, Element, Length};

use rustman_core::domain::protocol::Protocol;
use rustman_core::retry::{Backoff, Retry};

use crate::message::{Message, RequestMsg, RetryEdit};
use crate::state::tabs::RequestTabState;
use crate::ui::components::{Surface, field};
use crate::ui::theme::{SPACE_LG, SPACE_MD, SPACE_XS, TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM};

const TIMEOUT_WIDTH: f32 = 140.0;
const RETRY_FIELD_WIDTH: f32 = 90.0;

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
        (false, _) => {
            format!("Not a number of at least 1000, so the global {global_ms} ms is used.")
        }
    };
    column![
        row![
            text("Timeout (ms)")
                .size(TEXT_MD)
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            Space::new().width(Length::Fill),
            input,
        ]
        .align_y(Alignment::Center),
        text(hint).size(TEXT_SM).color(t.text_muted),
        Space::new().height(SPACE_MD),
    ]
    .push((tab.protocol != Protocol::Grpc).then(|| redirects(tab, t)))
    .push(retry_section(tab.retry, t))
    .spacing(SPACE_XS)
    .padding(SPACE_LG)
    .into()
}

fn redirects<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    column![
        checkbox(tab.follow_redirects.unwrap_or(true))
            .label("Follow redirects")
            .on_toggle(|follow| Message::Request(RequestMsg::FollowRedirectsToggled(follow)))
            .size(TEXT_MD)
            .text_size(TEXT_MD)
            .style(move |_, status| crate::ui::components::kv_table::checkbox_style(t, status)),
        text("Off returns a 3xx response as it is, with its Location header.")
            .size(TEXT_SM)
            .color(t.text_muted),
        Space::new().height(SPACE_MD),
    ]
    .spacing(SPACE_XS)
    .into()
}

fn toggle<'a>(
    label: &'static str,
    on: bool,
    edit: fn(bool) -> RetryEdit,
    t: &'a Tokens,
) -> Element<'a, Message> {
    checkbox(on)
        .label(label)
        .on_toggle(move |on| Message::Request(RequestMsg::RetryEdited(edit(on))))
        .size(TEXT_MD)
        .text_size(TEXT_MD)
        .style(move |_, status| crate::ui::components::kv_table::checkbox_style(t, status))
        .into()
}

fn number_field<'a>(
    label: &'static str,
    value: String,
    edit: fn(String) -> RetryEdit,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let input = text_input("0", &value)
        .on_input(move |text| Message::Request(RequestMsg::RetryEdited(edit(text))))
        .size(TEXT_SM)
        .padding([SPACE_XS + 1.0, SPACE_MD])
        .width(RETRY_FIELD_WIDTH)
        .style(move |_, s| field::field_on(t, s, Surface::Canvas));
    row![
        text(label).size(TEXT_MD).font(UI_FONT_MEDIUM).color(t.text),
        Space::new().width(Length::Fill),
        input,
    ]
    .align_y(Alignment::Center)
    .into()
}

fn retry_section<'a>(retry: Option<Retry>, t: &'a Tokens) -> Element<'a, Message> {
    let mut section = column![
        toggle("Retry when the request fails", retry.is_some(), RetryEdit::Enabled, t),
        text("The runner and Send try again after a failure. Scripts run once, on the last attempt's response.")
            .size(TEXT_SM)
            .color(t.text_muted),
    ]
    .spacing(SPACE_XS);
    if let Some(retry) = retry {
        section = section
            .push(number_field(
                "Retries (at most 10)",
                retry.count.to_string(),
                RetryEdit::Count,
                t,
            ))
            .push(number_field(
                "Delay (ms, at most 60000)",
                retry.delay_ms.to_string(),
                RetryEdit::DelayMs,
                t,
            ))
            .push(toggle(
                "Double the delay after each attempt",
                retry.backoff == Backoff::Exponential,
                RetryEdit::Exponential,
                t,
            ))
            .push(
                text("Retry on")
                    .size(TEXT_MD)
                    .font(UI_FONT_MEDIUM)
                    .color(t.text),
            )
            .push(toggle(
                "No response (refused, reset, timed out)",
                retry.on.network,
                RetryEdit::Network,
                t,
            ))
            .push(toggle(
                "Server errors (5xx)",
                retry.on.status_5xx,
                RetryEdit::ServerErrors,
                t,
            ))
            .push(toggle(
                "Too many requests (429)",
                retry.on.status_429,
                RetryEdit::RateLimits,
                t,
            ))
            .push(
                text("A Retry-After header of up to 60 seconds replaces the delay.")
                    .size(TEXT_SM)
                    .color(t.text_muted),
            );
    }
    section.into()
}
