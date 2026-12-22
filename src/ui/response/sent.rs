//! The response pane's Request tab: what went on the wire for the last hop,
//! after variables, scripts and auth, with credentials hidden until revealed.

use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Background, Element, Length};

use crate::domain::response::{SentHeader, SentRequest};
use crate::message::{Message, ResponseMsg};
use crate::state::tabs::RequestTabState;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::tooltip;
use crate::ui::icons;
use crate::ui::theme::{MONO, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens};
use crate::ui::widgets::kv_table;

const NAME_WIDTH: f32 = 200.0;

pub fn view<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    let Some(sent) = tab.response.as_ref().and_then(|r| r.sent.as_ref()) else {
        return kv_table::empty_state("Nothing was sent.");
    };
    let reveal = tab.sent_secrets_shown;
    let content = column![
        request_line(sent, reveal, t),
        headers(&sent.headers, reveal, t),
        body(&sent.body, t)
    ]
    .spacing(SPACE_LG);
    crate::ui::components::scroll::vertical(t, container(content).padding([SPACE_MD, SPACE_LG]))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn request_line<'a>(sent: &'a SentRequest, reveal: bool, t: &'a Tokens) -> Element<'a, Message> {
    let has_secrets = sent.headers.iter().any(|h| h.secret);
    let mut actions = row![].spacing(SPACE_XS).align_y(Alignment::Center);
    if has_secrets {
        let label = if reveal {
            "Hide credentials"
        } else {
            "Show credentials"
        };
        actions = actions.push(
            button(t, label, Variant::Ghost, Size::Compact)
                .on_press(Message::Response(ResponseMsg::SentSecretsToggled)),
        );
    }
    actions = actions.push(tooltip(
        t,
        icon_button(t, icons::copy(), IconSize::Small)
            .on_press(Message::Response(ResponseMsg::CopySentRequest)),
        "Copy as HTTP",
        None,
    ));
    row![
        text(sent.method.as_str())
            .size(TEXT_SM)
            .font(MONO)
            .color(t.accent),
        text(sent.url.as_str())
            .size(TEXT_SM)
            .font(MONO)
            .color(t.text)
            .width(Length::Fill)
            .wrapping(iced_core::text::Wrapping::WordOrGlyph),
        actions,
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

pub(in crate::ui) fn headers<'a>(
    headers: &'a [SentHeader],
    reveal: bool,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let mut rows = column![section_label("Headers", t)].spacing(0);
    for (i, header) in headers.iter().enumerate() {
        let masked = header.secret && !reveal;
        let stripe =
            (i % 2 == 0).then_some(Background::Color(crate::ui::theme::Palette::row_odd()));
        rows = rows.push(
            container(
                row![
                    text(header.name.as_str())
                        .size(TEXT_SM)
                        .font(MONO)
                        .color(t.accent)
                        .width(NAME_WIDTH),
                    text(header.shown(reveal))
                        .size(TEXT_SM)
                        .font(MONO)
                        .color(if masked { t.text_muted } else { t.text })
                        .width(Length::Fill)
                        .wrapping(iced_core::text::Wrapping::WordOrGlyph),
                ]
                .spacing(SPACE_MD),
            )
            .style(move |_| container::Style {
                background: stripe,
                ..Default::default()
            })
            .padding([2.0, SPACE_XS])
            .width(Length::Fill),
        );
    }
    if headers.is_empty() {
        rows = rows.push(text("No headers").size(TEXT_SM).color(t.text_muted));
    }
    rows.into()
}

pub(in crate::ui) fn body<'a>(body: &'a str, t: &'a Tokens) -> Element<'a, Message> {
    let content: Element<'a, Message> = if body.is_empty() {
        text("No body").size(TEXT_SM).color(t.text_muted).into()
    } else {
        text(body)
            .size(TEXT_SM)
            .font(MONO)
            .color(t.text)
            .width(Length::Fill)
            .wrapping(iced_core::text::Wrapping::WordOrGlyph)
            .into()
    };
    column![
        section_label("Body", t),
        content,
        Space::new().height(SPACE_LG)
    ]
    .spacing(SPACE_XS)
    .into()
}

fn section_label<'a>(label: &'a str, t: &'a Tokens) -> Element<'a, Message> {
    container(text(label).size(TEXT_CAPTION).color(t.text_muted))
        .padding([SPACE_XS, 0.0])
        .into()
}
