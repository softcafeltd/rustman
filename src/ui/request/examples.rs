use iced::{
    Alignment, Element, Length,
    widget::{button, column, container, row, scrollable, text, text_input},
};
use rustman_core::example::{MAX_EXAMPLES_PER_REQUEST, SavedExample};

use crate::{
    app::AppState,
    message::{CompareSource, ExampleMockField, Message, MocksMsg, RequestMsg, ResponseMsg},
    state::{mocks::MatcherKind, tabs::RequestTabState},
    ui::{
        components::protection::confirmation_checkbox,
        icons,
        styles::{self, tip},
        theme::{Palette, TEXT_CAPTION, TEXT_MD, TEXT_SM},
        widgets::kv_table,
    },
};

const PATH_WIDTH: f32 = 160.0;
const VALUE_WIDTH: f32 = 120.0;
const STATUS_WIDTH: f32 = 60.0;

pub fn view<'a>(tab: &'a RequestTabState, state: &'a AppState) -> Element<'a, Message> {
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
    content = content.push(matchers(tab, state));
    scrollable(content.padding(12).width(Length::Fill))
        .height(Length::Fill)
        .into()
}

/// Which params and headers a call must also carry for a mock to answer it
/// with this request.
fn matchers<'a>(tab: &'a RequestTabState, state: &'a AppState) -> Option<Element<'a, Message>> {
    let (collection_id, request_id) = tab.saved_as.as_ref()?;
    let marked = state
        .mocks
        .iter()
        .find(|mock| mock.collection_id == *collection_id)
        .and_then(|mock| mock.options.matchers.get(request_id));
    let mut boxes = column![].spacing(6);
    let mut has_rows = false;
    for (kind, rows, noun) in [
        (MatcherKind::Param, &tab.params, "Param"),
        (MatcherKind::Header, &tab.headers, "Header"),
    ] {
        let names = marked.map(|marked| match kind {
            MatcherKind::Param => &marked.params,
            MatcherKind::Header => &marked.headers,
        });
        for name in rows
            .iter()
            .filter(|row| row.enabled)
            .map(|row| row.key.trim())
            .filter(|name| !name.is_empty())
        {
            has_rows = true;
            boxes = boxes.push(confirmation_checkbox(
                state.tokens(),
                format!("{noun} {name}"),
                names.is_some_and(|names| names.iter().any(|known| known == name)),
                Message::Mocks(MocksMsg::MatcherToggled {
                    collection_id: collection_id.clone(),
                    request_id: request_id.clone(),
                    kind,
                    name: name.to_owned(),
                }),
            ));
        }
    }
    has_rows.then(|| {
        column![
            text("A mock answers with this request only when the call also has")
                .size(TEXT_CAPTION)
                .color(Palette::text_muted()),
            boxes,
        ]
        .spacing(6)
        .padding(iced::Padding::ZERO.top(8))
        .into()
    })
}

fn mock_fields(example: &SavedExample) -> Element<'_, Message> {
    let when = example.mock.when.as_ref();
    let input = |placeholder: &'static str, value: &str, width: f32, field: ExampleMockField| {
        let id = example.id.clone();
        text_input(placeholder, value)
            .on_input(move |text| {
                Message::Request(RequestMsg::ExampleMockEdited {
                    id: id.clone(),
                    field,
                    text,
                })
            })
            .size(TEXT_CAPTION)
            .padding([3, 8])
            .width(width)
            .style(styles::field_input)
    };
    let label = |words: &'static str| text(words).size(TEXT_CAPTION).color(Palette::text_subtle());
    let status = example
        .mock
        .status
        .map(|status| status.to_string())
        .unwrap_or_default();
    row![
        label("In a mock, use when body"),
        input(
            "$.type",
            when.map_or("", |when| when.path.as_str()),
            PATH_WIDTH,
            ExampleMockField::BodyPath,
        ),
        label("is"),
        input(
            "value",
            when.map_or("", |when| when.equals.as_str()),
            VALUE_WIDTH,
            ExampleMockField::BodyValue,
        ),
        label("and answer with status"),
        input("same", &status, STATUS_WIDTH, ExampleMockField::Status),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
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
        column![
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
            mock_fields(example),
        ]
        .spacing(4),
    )
    .into()
}
