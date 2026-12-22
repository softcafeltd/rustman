//! A connection that stays open: its settings beside its messages.

mod mqtt;
mod socket_io;

use iced::widget::{checkbox, column, container, row, text, text_editor, text_input};
use iced::{Alignment, Background, Border, Element, Length};
use rustman_core::domain::protocol::Protocol;

use crate::message::Message;
use crate::state::live::LivePanel;
use crate::state::tabs::RequestTabState;
use crate::ui::components::kv_table::checkbox_style;
use crate::ui::components::{Surface, field, hairline, scroll, vhairline};
use crate::ui::message_log::{self, Words};
use crate::ui::theme::{
    HAIRLINE, ICON_MD, LINE_SM, MONO, RADIUS_SM, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_MD,
    TEXT_SM, Tokens, UI_FONT_MEDIUM, line,
};

const WORDS: Words = Words {
    one: "message",
    empty: "Connected. Messages show here as they arrive.",
    is_two_way: true,
};
const LABEL_WIDTH: f32 = 104.0;
const EDITOR_HEIGHT: f32 = 104.0;
const FORM_SHARE: u16 = 2;
const LOG_SHARE: u16 = 3;

/// The settings to connect with, and the form to send with.
struct Form<'a> {
    connection: Element<'a, Message>,
    compose: Element<'a, Message>,
}

pub fn view<'a>(
    tab: &'a RequestTabState,
    is_side_by_side: bool,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let Form {
        connection,
        compose,
    } = match tab.effective_protocol() {
        Protocol::SocketIo => socket_io::form(tab, t),
        Protocol::Mqtt => mqtt::form(tab, t),
        Protocol::Http | Protocol::WebSocket | Protocol::Grpc => Form {
            connection: column![].into(),
            compose: column![].into(),
        },
    };
    let form: Element<'a, Message> = if is_side_by_side {
        column![connection, compose].spacing(SPACE_XL).into()
    } else {
        row![connection, compose].spacing(SPACE_XL).into()
    };
    let form = scroll::vertical(t, container(form).padding([SPACE_MD, SPACE_LG]));
    let log: Element<'a, Message> = match &tab.live.session {
        Some(session) => message_log::view(&session.log, &WORDS, t),
        None => container(
            text("Not connected yet. Press Connect to open the connection.")
                .size(TEXT_SM)
                .color(t.text_muted),
        )
        .padding([SPACE_MD, SPACE_LG])
        .into(),
    };
    if is_side_by_side {
        row![
            form.width(Length::FillPortion(FORM_SHARE))
                .height(Length::Fill),
            vhairline(t),
            container(log).width(Length::FillPortion(LOG_SHARE)),
        ]
        .into()
    } else {
        column![
            form.width(Length::Fill)
                .height(Length::FillPortion(FORM_SHARE)),
            hairline(t),
            container(log).height(Length::FillPortion(LOG_SHARE)),
        ]
        .into()
    }
}

fn heading<'a>(name: &'static str, t: &'a Tokens) -> Element<'a, Message> {
    text(name)
        .size(TEXT_MD)
        .font(UI_FONT_MEDIUM)
        .color(t.text)
        .into()
}

pub(in crate::ui) fn hint<'a>(words: &'static str, t: &'a Tokens) -> Element<'a, Message> {
    text(words)
        .size(TEXT_SM)
        .line_height(line(LINE_SM))
        .color(t.text_muted)
        .into()
}

fn problem<'a>(live: &'a LivePanel, t: &'a Tokens) -> Option<Element<'a, Message>> {
    let words = live.problem.as_deref()?;
    Some(
        text(words)
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .color(t.status.error)
            .into(),
    )
}

pub(in crate::ui) fn labelled<'a>(
    label: &'static str,
    control: impl Into<Element<'a, Message>>,
    t: &'a Tokens,
) -> Element<'a, Message> {
    row![
        text(label)
            .size(TEXT_SM)
            .color(t.text_muted)
            .width(LABEL_WIDTH),
        control.into(),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center)
    .into()
}

pub(in crate::ui) fn input<'a>(
    placeholder: &'static str,
    value: &str,
    edited: impl Fn(String) -> Message + 'a,
    t: &'a Tokens,
) -> text_input::TextInput<'a, Message> {
    text_input(placeholder, value)
        .on_input(edited)
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .width(Length::Fill)
        .style(move |_: &iced::Theme, status| field::field(t, status))
}

fn editor<'a>(
    label: &'static str,
    placeholder: &'static str,
    content: &'a text_editor::Content,
    edited: impl Fn(text_editor::Action) -> Message + 'a,
    t: &'a Tokens,
) -> Element<'a, Message> {
    column![
        text(label).size(TEXT_SM).color(t.text_muted),
        text_editor(content)
            .placeholder(placeholder)
            .on_action(edited)
            .font(MONO)
            .size(TEXT_SM)
            .height(EDITOR_HEIGHT)
            .style(move |_, status| {
                let is_engaged = !matches!(
                    status,
                    text_editor::Status::Active | text_editor::Status::Disabled
                );
                text_editor::Style {
                    background: Background::Color(t.surface),
                    border: Border {
                        color: field::field_border(t, Surface::Canvas, is_engaged),
                        width: HAIRLINE,
                        radius: RADIUS_SM.into(),
                    },
                    placeholder: t.text_subtle,
                    value: t.text,
                    selection: field::selection(t),
                }
            }),
    ]
    .spacing(SPACE_XS)
    .into()
}

fn tick<'a>(
    label: &'static str,
    is_on: bool,
    toggled: impl Fn(bool) -> Message + 'a,
    t: &'a Tokens,
) -> Element<'a, Message> {
    checkbox(is_on)
        .label(label)
        .on_toggle(toggled)
        .size(ICON_MD)
        .text_size(TEXT_SM)
        .style(move |_: &iced::Theme, status| checkbox_style(t, status))
        .into()
}
