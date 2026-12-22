//! The call that waits at a breakpoint, open for editing.

use iced::widget::{Space, column, container, row, text, text_editor, text_input};
use iced::{Alignment, Element, Length};
use rustman_core::text::human_size;

use crate::message::{CaptureMsg, Message, PausedMsg};
use crate::state::capture::rules::PausedForm;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::{field, hairline};
use crate::ui::theme::{
    LINE_SM, MONO, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_MD, TEXT_SM, Tokens, UI_FONT_MEDIUM, line,
};

const METHOD_WIDTH: f32 = 88.0;
const STATUS_WIDTH: f32 = 72.0;

fn send(msg: PausedMsg) -> Message {
    Message::Capture(CaptureMsg::Paused(msg))
}

/// Shows the first of `waiting` calls.
pub fn view<'a>(t: &'static Tokens, form: &'a PausedForm, waiting: usize) -> Element<'a, Message> {
    let head = container(head(t, form, waiting)).padding([SPACE_MD, SPACE_LG]);
    column![head, hairline(t), message(t, form)]
        .height(Length::Fill)
        .into()
}

fn head<'a>(t: &'static Tokens, form: &'a PausedForm, waiting: usize) -> Element<'a, Message> {
    let is_response = form.call.message.status.is_some();
    let title = if is_response {
        "Response paused"
    } else {
        "Request paused"
    };
    let until = chrono::DateTime::from_timestamp_millis(form.call.until).map(|until| {
        let until = until.with_timezone(&chrono::Local).format("%H:%M:%S");
        let others = match waiting.saturating_sub(1) {
            0 => String::new(),
            others => format!(" {others} more waiting."),
        };
        text(format!("Goes on unchanged at {until}.{others}"))
            .size(TEXT_SM)
            .color(t.text_muted)
    });
    let problem = form.problem.as_deref().map(|problem| {
        text(problem)
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .color(t.status.error)
    });
    column![
        row![
            text(title)
                .size(TEXT_MD)
                .font(UI_FONT_MEDIUM)
                .color(t.status.warning)
        ]
        .push(until)
        .spacing(SPACE_MD)
        .align_y(Alignment::Center),
        first_line(t, form, is_response),
        row![
            button(t, "Continue", Variant::Primary, Size::Compact)
                .on_press(send(PausedMsg::Continued)),
            button(t, "Abort", Variant::Ghost, Size::Compact).on_press(send(PausedMsg::Aborted)),
        ]
        .spacing(SPACE_XS),
    ]
    .push(problem)
    .spacing(SPACE_MD)
    .into()
}

fn first_line<'a>(
    t: &'static Tokens,
    form: &'a PausedForm,
    is_response: bool,
) -> Element<'a, Message> {
    let input = |value: &'a str, edited: fn(String) -> PausedMsg| {
        text_input("", value)
            .on_input(move |text| send(edited(text)))
            .on_submit(send(PausedMsg::Continued))
            .size(TEXT_SM)
            .font(MONO)
            .padding([SPACE_XS, SPACE_MD])
            .style(move |_: &iced::Theme, s| field::field(t, s))
    };
    if is_response {
        return row![
            text("Status").size(TEXT_SM).color(t.text_muted),
            input(&form.status, PausedMsg::StatusEdited).width(STATUS_WIDTH),
        ]
        .spacing(SPACE_MD)
        .align_y(Alignment::Center)
        .into();
    }
    row![
        input(&form.method, PausedMsg::MethodEdited).width(METHOD_WIDTH),
        input(&form.url, PausedMsg::UrlEdited).width(Length::Fill),
    ]
    .spacing(SPACE_XS)
    .into()
}

fn message<'a>(t: &'static Tokens, form: &'a PausedForm) -> Element<'a, Message> {
    let label = |content: &'static str| {
        container(text(content).size(TEXT_SM).color(t.text_muted)).padding([SPACE_XS, SPACE_LG])
    };
    let editor = |content: &'a text_editor::Content,
                  edited: fn(text_editor::Action) -> PausedMsg| {
        text_editor(content)
            .on_action(move |action| send(edited(action)))
            .font(MONO)
            .size(TEXT_SM)
            .padding([SPACE_XS, SPACE_LG])
            .style(crate::ui::styles::scripts_editor)
    };
    let body: Element<'a, Message> = match &form.body {
        Some(body) => editor(body, PausedMsg::BodyEdited)
            .height(Length::FillPortion(3))
            .into(),
        None => container(
            text(format!(
                "{} that can't be edited here: it goes on as it is.",
                human_size(form.call.message.body.len())
            ))
            .size(TEXT_SM)
            .line_height(line(LINE_SM))
            .color(t.text_muted),
        )
        .padding([SPACE_XS, SPACE_LG])
        .height(Length::FillPortion(3))
        .into(),
    };
    column![
        Space::new().height(SPACE_XS),
        label("Headers"),
        editor(&form.headers, PausedMsg::HeadersEdited).height(Length::FillPortion(2)),
        hairline(t),
        label("Body"),
        body,
    ]
    .height(Length::Fill)
    .into()
}
