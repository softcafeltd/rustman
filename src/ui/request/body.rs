use iced::{
    Background, Border, Color, Element, Length,
    widget::{Space, button, column, container, row, text},
};

use crate::{
    domain::request::{BodyType, FormField, FormFieldType},
    message::{Message, RequestMsg},
    state::tabs::RequestTabState,
    state::var_card::{
        body_field, form_key_field, form_value_field, graphql_query_field, graphql_variables_field,
    },
    ui::{icons, request::var_card::Vars, theme::Palette, widgets::var_hover::Overdraw},
};

pub fn view<'a>(tab: &'a RequestTabState, vars: &Vars<'a>) -> Element<'a, Message> {
    match tab.body_type {
        BodyType::None => container(
            column![
                text("No body").size(13).color(Palette::text_muted()),
                text("Pick a body type at the end of the tab bar")
                    .size(11)
                    .color(Palette::text_subtle()),
            ]
            .spacing(4)
            .align_x(iced::Alignment::Center),
        )
        .center_x(Length::Fill)
        .padding([24, 8])
        .into(),

        BodyType::Json | BodyType::Text | BodyType::Xml | BodyType::Html | BodyType::JavaScript => {
            let editor = tab
                .body_editor
                .view()
                .map(|m| Message::Request(RequestMsg::BodyEdited(m)));
            vars.wrap_editor(editor, body_field(), &tab.body_editor)
        }

        BodyType::Multipart | BodyType::FormData => form_data_view(tab, vars, true),
        BodyType::UrlEncoded => form_data_view(tab, vars, false),
        BodyType::Binary => binary_view(tab),

        BodyType::GraphQL => {
            // Postman's layout: query on top, variables underneath. Both panes
            // are code editors, so both keep their own undo history and the
            // shared gutter/theme look.
            let query: Element<Message> = vars.wrap_editor(
                tab.body_editor
                    .view()
                    .map(|m| Message::Request(RequestMsg::BodyEdited(m))),
                graphql_query_field(),
                &tab.body_editor,
            );
            let variables: Element<Message> = vars.wrap_editor(
                tab.graphql_variables_editor
                    .view()
                    .map(|m| Message::Request(RequestMsg::GraphQLVariablesEdited(m))),
                graphql_variables_field(),
                &tab.graphql_variables_editor,
            );

            column![
                pane_label("Query"),
                container(query)
                    .height(Length::FillPortion(3))
                    .width(Length::Fill),
                pane_label("Variables"),
                container(variables)
                    .height(Length::FillPortion(2))
                    .width(Length::Fill),
            ]
            .spacing(0)
            .height(Length::Fill)
            .into()
        }
    }
}

/// Expand + copy buttons for a form row, shown only when the value is in
/// preview mode (too big/multiline for an inline input). Small values stay
/// directly editable/selectable, so they need neither.
fn preview_actions<'a>(
    tab: &'a RequestTabState,
    field: &'a FormField,
    i: usize,
) -> Element<'a, Message> {
    let is_preview = field.field_type == FormFieldType::Text
        && !crate::ui::request::cell::is_inline(&field.value);
    if !is_preview {
        return Space::new().width(0).into();
    }
    let expanded = tab.form_viewers.contains_key(&field.id);
    row![
        button(
            (if expanded {
                icons::chevron_down()
            } else {
                icons::chevron_right()
            })
            .size(10)
            .color(Palette::text_muted())
        )
        .on_press(Message::Request(RequestMsg::FormValueExpandToggled(i)))
        .style(iced::widget::button::text)
        .padding([3, 4]),
        button(icons::copy().size(10).color(Palette::text_muted()))
            .on_press(Message::Request(RequestMsg::FormValueCopy(i)))
            .style(iced::widget::button::text)
            .padding([3, 4]),
    ]
    .spacing(0)
    .align_y(iced::Alignment::Center)
    .into()
}

/// Height of an expanded form value, in pixels. The page editor scrolls
/// internally, so the row never grows with the value.
const FORM_VIEWER_HEIGHT: f32 = 240.0;
const FORM_TEXT_SIZE: f32 = 12.0;

/// Paged full-value editor under an expanded preview row. Pages reuse the
/// response viewer's windowing (`page_starts`), and the page itself renders in
/// the shared code-editor UI — selectable, searchable, scrollable and
/// editable — so working with everything costs one bounded page regardless of
/// value size. Edits write back into the field value at once.
fn form_value_viewer<'a>(
    tab: &'a RequestTabState,
    field: &'a FormField,
) -> Option<Element<'a, Message>> {
    let viewer = tab.form_viewers.get(&field.id)?;
    let count = viewer.page_count();
    let page = viewer.page().min(count - 1);
    let (start, end) = viewer.page_span(&field.value);
    let index = field_index(tab, field);
    let editor: Element<'a, Message> = viewer.editor().view().map(move |editor_message| {
        Message::Request(RequestMsg::FormValueEdited(index, editor_message))
    });

    let prev = button(icons::arrow_left().size(11).color(Palette::text_muted()))
        .padding([4, 6])
        .style(iced::widget::button::text);
    let prev = if page > 0 {
        prev.on_press(Message::Request(RequestMsg::FormValuePagePrev(index)))
    } else {
        prev
    };
    let next = button(icons::arrow_right().size(11).color(Palette::text_muted()))
        .padding([4, 6])
        .style(iced::widget::button::text);
    let next = if page + 1 < count {
        next.on_press(Message::Request(RequestMsg::FormValuePageNext(index)))
    } else {
        next
    };
    Some(
        container(
            column![
                row![
                    prev,
                    text(format!("Page {}/{}", page + 1, count))
                        .size(10)
                        .color(Palette::text_muted()),
                    next,
                    Space::new().width(Length::Fill),
                    text(format!(
                        "{} of {}",
                        rustman_core::text::human_size(end - start),
                        rustman_core::text::human_size(field.value.len())
                    ))
                    .size(10)
                    .color(Palette::text_subtle()),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
                container(editor)
                    .height(Length::Fixed(FORM_VIEWER_HEIGHT))
                    .width(Length::Fill),
            ]
            .spacing(4),
        )
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(Palette::surface_high())),
            border: Border {
                color: Palette::border_subtle(),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        })
        .padding([6, 8])
        .width(Length::Fill)
        .into(),
    )
}

/// Row index of `field` for page messages (ids are stable, indices are not —
/// resolve at render time).
fn field_index(tab: &RequestTabState, field: &FormField) -> usize {
    tab.form_fields
        .iter()
        .position(|f| f.id == field.id)
        .unwrap_or(usize::MAX)
}

/// Section header above a split pane (GraphQL's Query / Variables).
fn pane_label(label: &'static str) -> Element<'static, Message> {
    container(text(label).size(10).color(Palette::text_muted()))
        .style(|_| iced::widget::container::Style {
            background: Some(Background::Color(Palette::background())),
            ..Default::default()
        })
        .padding(iced::Padding {
            top: 3.0,
            right: 8.0,
            bottom: 3.0,
            left: 8.0,
        })
        .width(Length::Fill)
        .into()
}

fn var_cell<'a>(
    vars: &Vars<'a>,
    field_id: String,
    placeholder: &'static str,
    value: &'a str,
    width: Length,
    on_input: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    let overdraw = Overdraw::default();
    let cell = crate::ui::request::cell::text_cell(
        placeholder,
        value,
        FORM_TEXT_SIZE,
        [4, 6],
        width,
        Some(overdraw.clone()),
        on_input,
    );
    if !crate::ui::request::cell::is_inline(value) {
        return cell;
    }
    vars.wrap(
        cell,
        field_id,
        vars.text(
            value,
            None,
            FORM_TEXT_SIZE,
            6.0,
            Palette::text(),
            Some(overdraw),
        ),
    )
}

fn binary_view(tab: &RequestTabState) -> Element<'_, Message> {
    let file = &tab.binary_file;
    let (title, detail) = match (&file.file_name, &file.file_data) {
        (Some(name), Some(data)) => (
            name.as_str(),
            rustman_core::text::human_size(data.len() / 4 * 3),
        ),
        (Some(name), None) => (
            name.as_str(),
            "Pick this file again before sending".to_owned(),
        ),
        (None, _) => (
            "No file selected",
            "The file's bytes are sent as the whole body".to_owned(),
        ),
    };
    let label = if file.file_name.is_some() {
        "Replace file"
    } else {
        "Select file"
    };
    container(
        column![
            text(title).size(13).color(Palette::text()),
            text(detail).size(11).color(Palette::text_subtle()),
            button(text(label).size(11))
                .on_press(Message::Request(RequestMsg::BinaryPickFile))
                .style(iced::widget::button::secondary)
                .padding([4, 12]),
        ]
        .spacing(6)
        .align_x(iced::Alignment::Center),
    )
    .center_x(Length::Fill)
    .padding([24, 8])
    .into()
}

fn form_data_view<'a>(
    tab: &'a RequestTabState,
    vars: &Vars<'a>,
    files: bool,
) -> Element<'a, Message> {
    let fields = &tab.form_fields;
    let mut col = column![].spacing(0);
    for (i, field) in fields.iter().enumerate() {
        let is_file = field.field_type == FormFieldType::File;
        let accent = Palette::accent();
        let muted = Palette::text_muted();

        let type_btn = button(
            text(if is_file { "File" } else { "Text" })
                .size(10)
                .color(if is_file { accent } else { muted }),
        )
        .on_press(Message::Request(RequestMsg::FormFieldTypeToggled(i)))
        .style(move |_, _| iced::widget::button::Style {
            background: if is_file {
                Some(Background::Color(Palette::accent_soft()))
            } else {
                None
            },
            text_color: if is_file { accent } else { muted },
            border: iced::Border {
                color: if is_file { accent } else { Color::TRANSPARENT },
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        })
        .padding([2, 6]);

        let value_widget: Element<Message> = if is_file {
            let label = field.file_name.as_deref().unwrap_or("Choose file…");
            row![
                button(text(label).size(11).color(Palette::text()))
                    .on_press(Message::Request(RequestMsg::FormFieldPickFile(i)))
                    .style(|_, s| iced::widget::button::Style {
                        background: Some(Background::Color(
                            if matches!(s, iced::widget::button::Status::Hovered) {
                                Palette::surface_raised()
                            } else {
                                Palette::surface_high()
                            }
                        )),
                        text_color: Palette::text(),
                        border: iced::Border {
                            color: Palette::border_subtle(),
                            width: 1.0,
                            radius: 6.0.into()
                        },
                        ..Default::default()
                    })
                    .padding([4, 10])
                    .width(Length::Fill),
            ]
            .width(Length::Fill)
            .into()
        } else {
            var_cell(
                vars,
                form_value_field(&field.id),
                "Value",
                &field.value,
                Length::Fill,
                move |s| Message::Request(RequestMsg::FormFieldValueChanged(i, s)),
            )
        };

        let type_btn: Element<Message> = if files || is_file {
            type_btn.into()
        } else {
            Space::new().width(0).into()
        };
        let row_el = container(
            row![
                type_btn,
                var_cell(
                    vars,
                    form_key_field(&field.id),
                    "Key",
                    &field.key,
                    120.into(),
                    move |s| Message::Request(RequestMsg::FormFieldKeyChanged(i, s)),
                ),
                value_widget,
                preview_actions(tab, field, i),
                button(icons::close().size(10).color(Palette::text_muted()))
                    .on_press(Message::Request(RequestMsg::FormFieldRemoved(i)))
                    .style(iced::widget::button::text)
                    .padding([3, 6]),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
        )
        .style(move |_| iced::widget::container::Style {
            background: if i % 2 == 0 {
                Some(Background::Color(Palette::row_odd()))
            } else {
                None
            },
            ..Default::default()
        })
        .padding(iced::Padding {
            top: 2.0,
            right: 8.0,
            bottom: 2.0,
            left: 8.0,
        })
        .width(Length::Fill);
        col = col.push(row_el);
        if let Some(expanded) = form_value_viewer(tab, field) {
            col = col.push(expanded);
        }
    }
    col = col.push(
        container(
            button(
                row![
                    text("+").size(13).color(Palette::accent()),
                    text(" Add field").size(11).color(Palette::text_muted()),
                ]
                .spacing(4)
                .align_y(iced::Alignment::Center),
            )
            .on_press(Message::Request(RequestMsg::FormFieldAdded))
            .style(iced::widget::button::text)
            .padding([6, 14]),
        )
        .width(Length::Fill),
    );
    crate::ui::components::scroll::vertical(crate::ui::theme::Palette::tokens(), col)
        .height(Length::Fill)
        .into()
}
