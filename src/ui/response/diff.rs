use iced::{
    Background, Element, Length,
    widget::{Space, button, checkbox, column, container, row, scrollable, text},
};
use rustman_core::diff::{Change, Diff, DiffLine};

use crate::{
    message::{Message, ResponseMsg},
    state::tabs::RequestTabState,
    ui::{
        styles,
        theme::{MONO, Palette, TEXT_CAPTION, TEXT_SM},
        widgets::kv_table,
    },
};

pub fn view(tab: &RequestTabState) -> Element<'_, Message> {
    let Some(comparison) = &tab.comparison else {
        return kv_table::empty_state("Nothing to compare.");
    };
    let header = row![
        text(format!(
            "{}  vs  {}",
            comparison.left_label, comparison.right_label
        ))
        .size(TEXT_SM)
        .color(Palette::text_muted()),
        text(comparison.summary())
            .size(TEXT_CAPTION)
            .color(match &comparison.result {
                Some(Err(_)) => Palette::error(),
                _ => Palette::text_subtle(),
            }),
        Space::new().width(Length::Fill),
        checkbox(comparison.normalised)
            .label("JSON normalised")
            .text_size(TEXT_SM)
            .on_toggle(|_| Message::Response(ResponseMsg::CompareToggleNormalised)),
        button(text("Close").size(TEXT_SM))
            .on_press(Message::Response(ResponseMsg::CompareClose))
            .padding([4, 8])
            .style(styles::ghost_button),
    ]
    .spacing(12)
    .padding([6, 12])
    .align_y(iced::Alignment::Center);
    let body: Element<Message> = match &comparison.result {
        Some(Ok(diff)) => lines(diff),
        _ => Space::new().into(),
    };
    column![header, body].into()
}

fn lines(diff: &Diff) -> Element<'_, Message> {
    let rows = diff
        .lines
        .iter()
        .fold(column![], |col, line| col.push(line_row(line)));
    scrollable(rows.width(Length::Fill))
        .height(Length::Fill)
        .into()
}

fn line_row(line: &DiffLine) -> Element<'_, Message> {
    let (mark, tint) = match line.change {
        Change::Equal => (' ', None),
        Change::Delete => ('-', Some(Palette::error())),
        Change::Insert => ('+', Some(Palette::success())),
    };
    let number = |n: Option<usize>| {
        text(n.map_or_else(String::new, |n| n.to_string()))
            .size(TEXT_CAPTION)
            .font(MONO)
            .color(Palette::text_subtle())
            .width(44)
            .align_x(iced::alignment::Horizontal::Right)
    };
    container(
        row![
            number(line.left),
            number(line.right),
            text(format!("{mark} {}", line.text))
                .size(TEXT_SM)
                .font(MONO),
        ]
        .spacing(10),
    )
    .width(Length::Fill)
    .padding([1, 8])
    .style(move |_| container::Style {
        background: tint.map(|c| Background::Color(iced::Color { a: 0.14, ..c })),
        ..Default::default()
    })
    .into()
}
