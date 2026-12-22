//! The list of a live connection's messages, and one of them in full.

use iced::widget::text::Wrapping;
use iced::widget::{Space, column, container, row, text, text_editor, text_input};
use iced::{Alignment, Background, Color, Element, Font, Length, Padding};

use crate::message::{LogMsg, Message};
use crate::state::message_log::{LogPhase, LogRow, MessageLog, OpenMessage};
use crate::ui::capture::table::drawn_rows;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::icon_button::{IconSize, icon_button};
use crate::ui::components::{field, hairline, scroll, status_dot, tooltip};
use crate::ui::icons;
use crate::ui::theme::{
    MONO, ROW_HEIGHT, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens, UI_FONT,
};

pub const LIST_ID: &str = "message-log";

const TIME: Length = Length::Fixed(88.0);
const WAY: Length = Length::Fixed(56.0);
const LABEL: Length = Length::FillPortion(2);
const TEXT: Length = Length::FillPortion(3);
const NOTE: Length = Length::Fixed(64.0);
const FILTER_WIDTH: f32 = 220.0;
const DETAIL_SHARE: u16 = 2;
const LIST_SHARE: u16 = 3;
const PADDING: Padding = Padding {
    top: 0.0,
    bottom: 0.0,
    left: SPACE_LG,
    right: SPACE_LG,
};

/// What the log says about the messages it is for.
pub struct Words {
    /// "event", "message".
    pub one: &'static str,
    pub empty: &'static str,
    /// Whether messages are sent as well, so rows say which way they went.
    pub is_two_way: bool,
}

pub fn view<'a>(log: &'a MessageLog, words: &Words, t: &'a Tokens) -> Element<'a, Message> {
    let list = column![toolbar(log, words, t), hairline(t), rows(log, words, t)]
        .height(Length::FillPortion(LIST_SHARE));
    match &log.open {
        Some(open) => column![list, hairline(t), detail(open, t)].into(),
        None => list.height(Length::Fill).into(),
    }
}

fn toolbar<'a>(log: &'a MessageLog, words: &Words, t: &'a Tokens) -> Element<'a, Message> {
    let (state, color) = match &log.phase {
        LogPhase::Connecting => ("Connecting…".to_owned(), t.text_muted),
        LogPhase::Failed(_) => ("Not connected".to_owned(), t.status.error),
        LogPhase::Live if log.is_paused => ("Paused".to_owned(), t.status.warning),
        LogPhase::Live => ("Live".to_owned(), t.status.success),
        LogPhase::Stopped => ("Stopped".to_owned(), t.text_muted),
        LogPhase::Ended => ("Ended".to_owned(), t.text_muted),
        LogPhase::Broken(reason) => (format!("Connection lost: {reason}"), t.status.error),
    };
    let count = match log.received() {
        1 => format!("1 {}", words.one),
        n => format!("{n} {}s", words.one),
    };
    let filter = text_input("Filter", &log.filter)
        .on_input(|typed| Message::Log(LogMsg::FilterEdited(typed)))
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_MD])
        .width(FILTER_WIDTH)
        .style(move |_: &iced::Theme, status| field::field(t, status));
    let pause = (log.phase == LogPhase::Live).then(|| {
        let label = if log.is_paused { "Resume" } else { "Pause" };
        button(t, label, Variant::Ghost, Size::Compact)
            .on_press(Message::Log(LogMsg::Paused(!log.is_paused)))
    });
    container(
        row![
            status_dot::dot(color),
            text(state)
                .size(TEXT_SM)
                .color(color)
                .wrapping(Wrapping::None),
            text(count).size(TEXT_SM).color(t.text_muted),
            Space::new().width(Length::Fill),
            filter,
        ]
        .push(pause)
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
    )
    .padding([SPACE_XS, SPACE_LG])
    .into()
}

fn rows<'a>(log: &'a MessageLog, words: &Words, t: &'a Tokens) -> Element<'a, Message> {
    let len = log.listed_len();
    if len == 0 {
        let note = match &log.phase {
            LogPhase::Failed(reason) => reason.clone(),
            LogPhase::Connecting => "Waiting for the server.".to_owned(),
            _ if log.received() > 0 => format!("No {} matches.", words.one),
            LogPhase::Live => words.empty.to_owned(),
            _ => format!("No {} arrived.", words.one),
        };
        return container(text(note).size(TEXT_SM).color(t.text_muted))
            .padding([SPACE_MD, SPACE_LG])
            .height(Length::Fill)
            .into();
    }
    let is_two_way = words.is_two_way;
    iced::widget::responsive(move |size| {
        let end = (len as f32 * ROW_HEIGHT - size.height).max(0.0);
        let follows = !log.is_scrolled_back && !log.is_paused;
        let drawn = drawn_rows(
            len,
            log.scroll_offset.min(end),
            follows.then_some(end),
            size.height,
        );
        let gap = |rows: usize| Space::new().height(rows as f32 * ROW_HEIGHT);
        let mut list = column![];
        let mut next = 0;
        for range in drawn {
            list = list.push(gap(range.start - next));
            next = range.end;
            for shown in log.listed(range) {
                let is_open = log.open.as_ref().is_some_and(|open| open.seq == shown.seq);
                list = list.push(message_row(shown, is_open, is_two_way, t));
            }
        }
        scroll::vertical(t, list.push(gap(len - next)))
            .id(LIST_ID)
            .on_scroll(|viewport| {
                let offset = viewport.absolute_offset().y;
                let end = viewport.content_bounds().height - viewport.bounds().height;
                Message::Log(LogMsg::Scrolled {
                    offset,
                    is_at_end: offset >= end - 1.0,
                })
            })
            .height(Length::Fill)
            .into()
    })
    .into()
}

fn message_row<'a>(
    shown: &'a LogRow,
    is_open: bool,
    is_two_way: bool,
    t: &'a Tokens,
) -> Element<'a, Message> {
    let way = is_two_way.then(|| {
        let (name, color) = if shown.entry.is_sent {
            ("Sent", t.text_muted)
        } else {
            ("Received", t.status.success)
        };
        cell(name, WAY, color, UI_FONT)
    });
    let head = row![cell(&shown.time, TIME, t.text_muted, MONO)]
        .push(way)
        .spacing(SPACE_MD);
    let content = row![
        head,
        cell(&shown.entry.label, LABEL, t.accent_text, UI_FONT),
        cell(&shown.preview, TEXT, t.text, MONO),
        cell(&shown.entry.note, NOTE, t.text_muted, UI_FONT),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    iced::widget::button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding(PADDING)
        .on_press(Message::Log(LogMsg::RowPressed(shown.seq)))
        .style(move |_, status| {
            use iced::widget::button::Status;
            let fill = match status {
                _ if is_open => Some(t.accent_soft),
                Status::Hovered | Status::Pressed => Some(t.hover),
                _ => None,
            };
            iced::widget::button::Style {
                background: fill.map(Background::Color),
                text_color: t.text,
                ..Default::default()
            }
        })
        .into()
}

fn cell<'a>(shown: &'a str, width: Length, color: Color, font: Font) -> Element<'a, Message> {
    container(
        text(shown)
            .size(TEXT_CAPTION)
            .font(font)
            .color(color)
            .wrapping(Wrapping::None),
    )
    .width(width)
    .clip(true)
    .into()
}

fn detail<'a>(open: &'a OpenMessage, t: &'a Tokens) -> Element<'a, Message> {
    let close = icon_button(t, icons::close(), IconSize::Small)
        .on_press(Message::Log(LogMsg::DetailClosed));
    let head = row![
        text(open.label.as_str()).size(TEXT_SM).color(t.text),
        Space::new().width(Length::Fill),
        button(t, "Copy", Variant::Ghost, Size::Compact).on_press(Message::Log(LogMsg::Copied)),
        tooltip::tooltip(t, close, "Close", None),
    ]
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    let body = text_editor(&open.detail)
        .on_action(|action| Message::Log(LogMsg::DetailEdited(action)))
        .font(MONO)
        .size(TEXT_SM)
        .padding([SPACE_XS, SPACE_LG])
        .height(Length::Fill)
        .style(move |_, _| text_editor::Style {
            background: Background::Color(t.canvas),
            border: iced::Border::default(),
            placeholder: t.text_muted,
            value: t.text,
            selection: field::selection(t),
        });
    column![container(head).padding([SPACE_XS, SPACE_LG]), body]
        .height(Length::FillPortion(DETAIL_SHARE))
        .into()
}
