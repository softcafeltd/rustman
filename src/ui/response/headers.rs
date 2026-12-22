use iced::{
    Background, Border, Element, Length,
    widget::{Column, column, container, row, text},
};

use crate::{
    message::Message,
    state::tabs::RequestTabState,
    ui::{
        theme::{Palette, SPACE_MD, SPACE_XS, TEXT_MD, UI_FONT_MEDIUM},
        widgets::kv_table,
    },
};

pub fn view(tab: &RequestTabState) -> Element<'_, Message> {
    let Some(resp) = &tab.response else {
        return kv_table::empty_state("No response yet.");
    };

    let mut entries: Vec<_> = resp.headers.iter().collect();
    entries.sort_by_key(|(k, _)| k.as_str());

    let trailers = resp.grpc.as_ref().map_or(&[][..], |grpc| &grpc.trailers);
    if entries.is_empty() && trailers.is_empty() {
        return kv_table::empty_state("No response headers.");
    }

    let mut all = table(entries.into_iter());
    if !trailers.is_empty() {
        let heading = text("Trailers")
            .size(TEXT_MD)
            .font(UI_FONT_MEDIUM)
            .color(Palette::text());
        all = all
            .push(container(heading).padding([SPACE_MD, SPACE_XS]))
            .push(table(trailers.iter().map(|(name, value)| (name, value))));
    }
    crate::ui::components::scroll::vertical(crate::ui::theme::Palette::tokens(), all)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn table<'a>(rows: impl Iterator<Item = (&'a String, &'a String)>) -> Column<'a, Message> {
    let mut col = column![].spacing(0);
    for (i, (k, v)) in rows.enumerate() {
        let bg = if i % 2 == 0 {
            Some(Background::Color(Palette::row_odd()))
        } else {
            None
        };
        let key = k.clone();
        let val = v.clone();
        col = col
            .push(
                container(
                    row![
                        container(
                            text(format!("{}", i + 1))
                                .size(10)
                                .color(Palette::text_subtle())
                                .font(crate::ui::theme::MONO),
                        )
                        .width(32)
                        .padding([2, 4]),
                        container(
                            text(key)
                                .size(11)
                                .color(Palette::accent())
                                .font(crate::ui::theme::MONO),
                        )
                        .width(200)
                        .padding([2, 4]),
                        container(
                            text(val)
                                .size(11)
                                .color(Palette::text())
                                .font(crate::ui::theme::MONO)
                                .width(Length::Fill)
                                .wrapping(iced_core::text::Wrapping::WordOrGlyph),
                        )
                        .width(Length::Fill)
                        .padding([2, 4]),
                    ]
                    .align_y(iced::Alignment::Center)
                    .width(Length::Fill),
                )
                .style(move |_| iced::widget::container::Style {
                    background: bg,
                    border: Border {
                        color: Palette::border_subtle(),
                        width: 0.0,
                        radius: 0.0.into(),
                    },
                    ..Default::default()
                })
                .padding([1, 4])
                .width(Length::Fill),
            )
            .padding(iced::padding::right(12).left(2).top(4).bottom(4));
    }

    col
}
