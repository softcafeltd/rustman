use iced::{
    Alignment, Element, Length,
    widget::{button, column, container, row, scrollable, text, text_input},
};
use rustman_core::example::{MAX_EXAMPLES_PER_REQUEST, SavedExample};

use crate::{
    message::{CompareSource, Message, RequestMsg, ResponseMsg},
    state::tabs::RequestTabState,
    ui::{
        icons,
        styles::{self, tip},
        theme::{Palette, TEXT_CAPTION, TEXT_MD, TEXT_SM},
        widgets::kv_table,
    },
};

pub fn view(tab: &RequestTabState) -> Element<'_, Message> {
    if tab.examples.is_empty() {
        return kv_table::empty_state(
            "No examples yet. Send the request, then use Save as example on the response.",
        );
    }
    let mut content = column![
        text(format!("Examples ({} of {MAX_EXAMPLES_PER_REQUEST})", tab.examples.len()))
            .size(TEXT_MD)
            .color(Palette::text_muted()),
        text("Saved with the request, so they go into Git commits and exports. Set-Cookie and Authorization headers are dropped and token-like values are blanked.")
            .size(TEXT_CAPTION)
            .color(Palette::text_subtle()),
    ]
    .spacing(6);
    for example in &tab.examples {
        content = content.push(example_row(example, tab.response.is_some()));
    }
    scrollable(content.padding(12).width(Length::Fill))
        .height(Length::Fill)
        .into()
}

fn example_row(example: &SavedExample, can_compare: bool) -> Element<'_, Message> {
    let id = example.id.clone();
    let rename = {
        let id = id.clone();
        move |name: String| {
            Message::Request(RequestMsg::ExampleRename {
                id: id.clone(),
                name,
            })
        }
    };
    let status = text(format!("{} {}", example.status, example.status_text))
        .size(TEXT_SM)
        .color(if example.status < 400 {
            Palette::success()
        } else {
            Palette::error()
        });
    let size = text(format!("{} B", example.body.len()))
        .size(TEXT_CAPTION)
        .color(Palette::text_subtle());
    let action = |label: &'static str, icon: iced::widget::Text<'static>, msg: Option<Message>| {
        tip(
            button(icon.size(11))
                .on_press_maybe(msg)
                .padding([4, 6])
                .style(styles::ghost_button),
            label,
        )
    };
    container(
        row![
            text_input("Name", &example.name)
                .on_input(rename)
                .size(TEXT_SM)
                .padding([4, 8])
                .width(220)
                .style(styles::field_input),
            status,
            size,
            iced::widget::Space::new().width(Length::Fill),
            action(
                "Show in the response pane",
                icons::eye(),
                Some(Message::Request(RequestMsg::ExampleOpen(id.clone()))),
            ),
            action(
                if can_compare {
                    "Compare with the current response"
                } else {
                    "Send the request to compare"
                },
                icons::columns(),
                can_compare.then(|| Message::Response(ResponseMsg::CompareStart(
                    CompareSource::Example(id.clone())
                ))),
            ),
            action(
                "Delete",
                icons::trash(),
                Some(Message::Request(RequestMsg::ExampleDelete(id)))
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .into()
}
