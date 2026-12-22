//! The list of captures. Only the rows in view are built, so 5 000 of them
//! scroll like 50.

use std::ops::Range;

use iced::widget::text::Wrapping;
use iced::widget::{Space, column, container, responsive, row, text};
use iced::{Alignment, Background, Color, Element, Font, Length, Padding};
use rustman_core::capture::Capture;
use rustman_core::text::human_size;

use super::LIST_ID;
use crate::app::AppState;
use crate::message::{CaptureMsg, Message};
use crate::state::capture::visible_rows;
use crate::ui::components::{hairline, scroll, status_dot};
use crate::ui::theme::{
    CONTROL_SM, MONO, ROW_HEIGHT, SPACE_LG, SPACE_MD, TEXT_CAPTION, TEXT_SM, Tokens, UI_FONT,
    UI_FONT_MEDIUM,
};

const METHOD: Length = Length::Fixed(68.0);
const HOST: Length = Length::FillPortion(2);
const PATH: Length = Length::FillPortion(3);
const STATUS: Length = Length::Fixed(56.0);
const TYPE: Length = Length::Fixed(112.0);
const SIZE: Length = Length::Fixed(68.0);
const TIME: Length = Length::Fixed(68.0);
/// Under this width the type column gives its room to the path.
const TYPE_SHOWN_FROM: f32 = 640.0;

const PADDING: Padding = Padding {
    top: 0.0,
    bottom: 0.0,
    left: SPACE_LG,
    right: SPACE_LG,
};

pub fn view<'a>(state: &'a AppState, t: &'static Tokens) -> Element<'a, Message> {
    responsive(move |size| {
        let has_type = size.width >= TYPE_SHOWN_FROM;
        column![
            header(t, has_type),
            hairline(t),
            rows(state, t, size.height - CONTROL_SM, has_type)
        ]
        .into()
    })
    .into()
}

fn header<'a>(t: &'static Tokens, has_type: bool) -> Element<'a, Message> {
    let name = |label: &'static str, width| {
        text(label)
            .size(TEXT_CAPTION)
            .font(UI_FONT_MEDIUM)
            .color(t.text_muted)
            .width(width)
    };
    container(
        row![
            name("Method", METHOD),
            name("Host", HOST),
            name("Path", PATH),
            name("Status", STATUS)
        ]
        .push(has_type.then(|| name("Type", TYPE)))
        .push(name("Size", SIZE).align_x(Alignment::End))
        .push(name("Time", TIME).align_x(Alignment::End))
        .spacing(SPACE_MD),
    )
    .padding(PADDING)
    .center_y(CONTROL_SM)
    .into()
}

fn rows<'a>(
    state: &'a AppState,
    t: &'static Tokens,
    viewport: f32,
    has_type: bool,
) -> Element<'a, Message> {
    let panel = &state.capture;
    if panel.listed.is_empty() {
        return container(text("No captures match.").size(TEXT_SM).color(t.text_muted))
            .padding([SPACE_MD, SPACE_LG])
            .height(Length::Fill)
            .into();
    }
    let len = panel.listed.len();
    let end = (len as f32 * ROW_HEIGHT - viewport).max(0.0);
    let drawn = drawn_rows(
        len,
        panel.scroll_offset.min(end),
        (!panel.is_scrolled_back).then_some(end),
        viewport,
    );
    let mut list = column![];
    let mut next = 0;
    for range in drawn {
        list = list.push(gap(range.start - next));
        next = range.end;
        for capture in panel.listed[range]
            .iter()
            .filter_map(|id| panel.buffer.get(*id))
        {
            let is_selected = panel.selected.contains(&capture.id);
            list = list.push(capture_row(t, capture, is_selected, has_type));
        }
    }
    scroll::vertical(t, list.push(gap(len - next)))
        .id(LIST_ID)
        .on_scroll(|viewport| {
            let offset = viewport.absolute_offset().y;
            let end = viewport.content_bounds().height - viewport.bounds().height;
            Message::Capture(CaptureMsg::Scrolled {
                offset,
                is_at_end: offset >= end - 1.0,
            })
        })
        .height(Length::Fill)
        .into()
}

fn gap<'a>(rows: usize) -> Element<'a, Message> {
    Space::new().height(rows as f32 * ROW_HEIGHT).into()
}

/// The rows to build: the ones in view and, while the list follows its end,
/// also the ones it is about to be scrolled to.
pub fn drawn_rows(
    len: usize,
    offset: f32,
    end: Option<f32>,
    viewport: f32,
) -> impl Iterator<Item = Range<usize>> {
    let shown = visible_rows(len, offset, viewport, ROW_HEIGHT);
    let coming = end.map(|end| visible_rows(len, end, viewport, ROW_HEIGHT));
    let (first, second) = match coming {
        Some(coming) if coming.start <= shown.end => (shown.start..coming.end, None),
        coming => (shown, coming),
    };
    std::iter::once(first).chain(second)
}

fn capture_row<'a>(
    t: &'static Tokens,
    capture: &'a Capture,
    is_selected: bool,
    has_type: bool,
) -> Element<'a, Message> {
    let (status, color) = outcome(t, capture);
    let target = if capture.tunnel {
        "Encrypted"
    } else {
        capture.target()
    };
    let media_type = capture
        .response_type()
        .split(';')
        .next()
        .unwrap_or_default();
    let method_width = 68.0;
    let content = row![
        status_dot::method_badge(t, &capture.method, method_width),
        cell(capture.host(), HOST, t.text, MONO),
        cell(
            target,
            PATH,
            if capture.tunnel { t.text_muted } else { t.text },
            if capture.tunnel { UI_FONT } else { MONO }
        ),
        cell(status, STATUS, color, UI_FONT_MEDIUM),
    ]
    .push(has_type.then(|| cell(media_type, TYPE, t.text_muted, UI_FONT)))
    .push(number(
        t,
        human_size(usize::try_from(capture.response_body.size).unwrap_or(usize::MAX)),
        SIZE,
    ))
    .push(number(
        t,
        if capture.finished {
            duration(capture.timings.total_ms)
        } else {
            String::new()
        },
        TIME,
    ))
    .spacing(SPACE_MD)
    .align_y(Alignment::Center);
    iced::widget::button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding(PADDING)
        .on_press(Message::Capture(CaptureMsg::RowPressed(capture.id)))
        .style(move |_, status| {
            use iced::widget::button::Status;
            let fill = match status {
                _ if is_selected => Some(t.accent_soft),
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

fn outcome(t: &'static Tokens, capture: &Capture) -> (String, Color) {
    match capture.status {
        _ if capture.error.is_some() => ("Failed".to_owned(), t.status.error),
        Some(status) => (status.to_string(), t.status_color(status)),
        None if capture.finished => (String::new(), t.text_muted),
        None => ("Open".to_owned(), t.text_muted),
    }
}

fn cell<'a>(
    content: impl text::IntoFragment<'a>,
    width: Length,
    color: Color,
    font: Font,
) -> Element<'a, Message> {
    container(
        text(content)
            .size(TEXT_SM)
            .font(font)
            .color(color)
            .wrapping(Wrapping::None),
    )
    .width(width)
    .clip(true)
    .into()
}

fn number<'a>(t: &'static Tokens, value: String, width: Length) -> Element<'a, Message> {
    text(value)
        .size(TEXT_SM)
        .color(t.text_muted)
        .width(width)
        .align_x(Alignment::End)
        .wrapping(Wrapping::None)
        .into()
}

fn duration(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_that_follows_draws_its_new_end_ahead_of_the_scroll() {
        let rows = |offset, end| drawn_rows(1_000, offset, end, 280.0).collect::<Vec<_>>();
        let end = 1_000.0 * ROW_HEIGHT - 280.0;
        assert_eq!(rows(0.0, None), [0..15]);
        assert_eq!(rows(0.0, Some(end)), [0..15, 986..1_000]);
        assert_eq!(rows(end, Some(end)), [986..1_000]);
        assert_eq!(rows(end - 56.0, Some(end)), [984..1_000]);
    }
}
