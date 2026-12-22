use iced::{
    Alignment, Element, Length,
    widget::{
        Space, button, checkbox, column, container, pick_list, row, scrollable, text, text_input,
    },
};
use rustman_core::checks::{Check, Extractor, Op, Subject, VariableScope};

use crate::{
    message::{CheckEdit, ExtractEdit, Message, RequestMsg},
    state::tabs::RequestTabState,
    ui::{
        icons,
        styles::{self, tip},
        theme::{Palette, TEXT_CAPTION, TEXT_MD, TEXT_SM},
    },
};

pub const KINDS: [&str; 6] = ["Status", "Time", "Header", "JSON path", "Body", "Size"];
const SCOPES: [&str; 3] = ["Environment", "Collection", "Global"];

pub fn op_labels() -> Vec<&'static str> {
    Op::ALL.iter().map(|op| op.label()).collect()
}

pub fn op_from_label(label: &str) -> Option<Op> {
    Op::ALL.into_iter().find(|op| op.label() == label)
}

pub fn scope_from_label(label: &str) -> Option<VariableScope> {
    VariableScope::ALL
        .into_iter()
        .find(|scope| scope.label() == label)
}

pub fn view(tab: &RequestTabState) -> Element<'_, Message> {
    let mut content = column![
        text("Checks")
            .size(TEXT_MD)
            .color(Palette::text_muted()),
        text("Run after the response arrives. A failed check fails the request in the runner and the CLI.")
            .size(TEXT_CAPTION)
            .color(Palette::text_subtle()),
    ]
    .spacing(6);
    for check in &tab.checks.rules {
        content = content.push(check_row(check));
    }
    content = content.push(add_button(
        "Add check",
        Message::Request(RequestMsg::CheckAdd),
    ));

    content = content.push(Space::new().height(12));
    content = content.push(
        text("Save from response")
            .size(TEXT_MD)
            .color(Palette::text_muted()),
    );
    content = content.push(
        text("Copy a value from the response into a variable for the next request.")
            .size(TEXT_CAPTION)
            .color(Palette::text_subtle()),
    );
    for extractor in &tab.checks.extractors {
        content = content.push(extractor_row(extractor));
    }
    content = content.push(add_button(
        "Add variable",
        Message::Request(RequestMsg::ExtractAdd),
    ));

    scrollable(content.padding(12).width(Length::Fill))
        .height(Length::Fill)
        .into()
}

fn add_button(label: &'static str, msg: Message) -> Element<'static, Message> {
    button(
        row![icons::plus().size(11), text(label).size(TEXT_SM)]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .on_press(msg)
    .padding([4, 8])
    .style(styles::ghost_button)
    .into()
}

fn kind_picker<'a>(
    subject: &Subject,
    on_pick: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    pick_list(&KINDS[..], Some(subject.kind()), move |kind: &str| {
        on_pick(kind.to_owned())
    })
    .text_size(TEXT_SM)
    .padding([5, 10])
    .style(styles::pick_list)
    .width(110)
    .into()
}

fn argument_input<'a>(
    subject: &Subject,
    on_input: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    match subject {
        Subject::Header(arg) => text_input("Header name", arg)
            .on_input(on_input)
            .size(TEXT_SM)
            .padding([4, 8])
            .width(150)
            .style(styles::field_input)
            .into(),
        Subject::Json(arg) => text_input("$.path", arg)
            .on_input(on_input)
            .size(TEXT_SM)
            .padding([4, 8])
            .width(180)
            .style(styles::field_input)
            .into(),
        _ => Space::new().width(0).into(),
    }
}

fn remove_button(msg: Message) -> Element<'static, Message> {
    tip(
        button(icons::close().size(11))
            .on_press(msg)
            .padding([4, 6])
            .style(styles::ghost_button),
        "Remove",
    )
}

fn check_row(check: &Check) -> Element<'_, Message> {
    let id = check.id.clone();
    let edit = {
        let id = id.clone();
        move |edit: CheckEdit| Message::Request(RequestMsg::CheckEdit(id.clone(), edit))
    };
    let mut line = row![
        checkbox(check.enabled).on_toggle({
            let edit = edit.clone();
            move |_| edit(CheckEdit::Toggle)
        }),
        kind_picker(&check.subject, {
            let edit = edit.clone();
            move |kind| edit(CheckEdit::Kind(kind))
        }),
        argument_input(&check.subject, {
            let edit = edit.clone();
            move |arg| edit(CheckEdit::Arg(arg))
        }),
        pick_list(op_labels(), Some(check.op.label()), {
            let edit = edit.clone();
            move |label: &str| edit(CheckEdit::Op(op_from_label(label).unwrap_or(Op::Equals)))
        })
        .text_size(TEXT_SM)
        .padding([5, 10])
        .style(styles::pick_list)
        .width(150),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if check.op.takes_value() {
        line = line.push(
            text_input("Expected", &check.expected)
                .on_input({
                    let edit = edit.clone();
                    move |value| edit(CheckEdit::Expected(value))
                })
                .size(TEXT_SM)
                .padding([4, 8])
                .width(180)
                .style(styles::field_input),
        );
    }
    line.push(remove_button(edit(CheckEdit::Remove))).into()
}

fn extractor_row(extractor: &Extractor) -> Element<'_, Message> {
    let id = extractor.id.clone();
    let edit = move |edit: ExtractEdit| Message::Request(RequestMsg::ExtractEdit(id.clone(), edit));
    container(
        row![
            checkbox(extractor.enabled).on_toggle({
                let edit = edit.clone();
                move |_| edit(ExtractEdit::Toggle)
            }),
            kind_picker(&extractor.from, {
                let edit = edit.clone();
                move |kind| edit(ExtractEdit::Kind(kind))
            }),
            argument_input(&extractor.from, {
                let edit = edit.clone();
                move |arg| edit(ExtractEdit::Arg(arg))
            }),
            text("→").size(TEXT_SM).color(Palette::text_subtle()),
            pick_list(&SCOPES[..], Some(extractor.scope.label()), {
                let edit = edit.clone();
                move |label: &str| {
                    edit(ExtractEdit::Scope(
                        scope_from_label(label).unwrap_or(VariableScope::Environment),
                    ))
                }
            })
            .text_size(TEXT_SM)
            .padding([5, 10])
            .style(styles::pick_list)
            .width(120),
            text_input("Variable name", &extractor.name)
                .on_input({
                    let edit = edit.clone();
                    move |name| edit(ExtractEdit::Name(name))
                })
                .size(TEXT_SM)
                .padding([4, 8])
                .width(160)
                .style(styles::field_input),
            remove_button(edit(ExtractEdit::Remove)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .into()
}
