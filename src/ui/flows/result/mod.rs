//! How a node ran: what it sent and got back, or what became of it.

use iced::Element;
use iced::widget::{column, row, text};
use rustman_core::domain::response::SentRequest;
use rustman_core::flow::{NodeResult, RequestResult};

use crate::message::Message;
use crate::state::flows::Step;
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::theme::{LINE_SM, MONO, SPACE_MD, SPACE_XS, TEXT_SM, Tokens, UI_FONT_MEDIUM, line};

const MASK: &str = "••••••";
/// More than this much of a body is slow to lay out and seldom read here.
const BODY_SHOWN: usize = 8 * 1024;

pub(super) fn view<'a>(t: &'static Tokens, step: &'a Step) -> Element<'a, Message> {
    let content = column![section(t, "Last run")].spacing(SPACE_MD);
    match &step.result {
        NodeResult::Request(result) => content.push(request(t, result, step.body_cut)),
        NodeResult::Condition(verdict) => content.push(plain(
            t,
            if *verdict {
                "The condition was true."
            } else {
                "The condition was false."
            },
        )),
        NodeResult::Each { index, total } => {
            content.push(plain(t, format!("Item {} of {total}.", index + 1)))
        }
        NodeResult::Done => content.push(plain(t, "All items were gone through.")),
        NodeResult::Failed(message) => content.push(
            text(message.as_str())
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .color(t.status.error),
        ),
        NodeResult::Delay | NodeResult::Variables | NodeResult::Script | NodeResult::Stop => {
            content.push(plain(t, "Done."))
        }
    }
    .into()
}

fn section<'a>(t: &'static Tokens, name: &'static str) -> Element<'a, Message> {
    text(name)
        .size(TEXT_SM)
        .font(UI_FONT_MEDIUM)
        .color(t.text_muted)
        .into()
}

fn plain<'a>(t: &'static Tokens, content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(content)
        .size(TEXT_SM)
        .line_height(line(LINE_SM))
        .color(t.text)
        .into()
}

fn mono<'a>(t: &'static Tokens, content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(content)
        .size(TEXT_SM)
        .line_height(line(LINE_SM))
        .font(MONO)
        .color(t.text)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into()
}

fn request<'a>(
    t: &'static Tokens,
    result: &'a RequestResult,
    body_cut: bool,
) -> Element<'a, Message> {
    let outcome = &result.outcome;
    let status = match outcome.status {
        _ if outcome.skipped => "Skipped by its script".to_owned(),
        0 => "No response".to_owned(),
        status => format!("{status} in {} ms", outcome.duration_ms),
    };
    let color = if outcome.passed && outcome.status < 400 {
        t.status.success
    } else {
        t.status.error
    };
    let mut content = column![
        text(status).size(TEXT_SM).color(color),
        mono(t, format!("{} {}", outcome.method, outcome.url)),
    ]
    .spacing(SPACE_MD);
    if let Some(error) = &outcome.error {
        content = content.push(text(error.as_str()).size(TEXT_SM).color(t.status.error));
    }
    if !outcome.unresolved.is_empty() {
        let names: Vec<String> = outcome
            .unresolved
            .iter()
            .map(|name| format!("{{{{{name}}}}}"))
            .collect();
        content = content.push(
            text(format!(
                "Sent as written, not defined: {}",
                names.join(", ")
            ))
            .size(TEXT_SM)
            .color(t.status.warning),
        );
    }
    if !outcome.tests.is_empty() {
        let tests = outcome.tests.iter().map(|test| {
            let (verdict, color) = if test.passed {
                ("Pass", t.status.success)
            } else {
                ("Fail", t.status.error)
            };
            row![
                text(verdict).size(TEXT_SM).color(color),
                plain(t, test.name.as_str())
            ]
            .spacing(SPACE_MD)
            .into()
        });
        content = content.push(section(t, "Tests")).push(column(tests));
    }
    if !result.logs.is_empty() {
        content = content
            .push(section(t, "Console"))
            .push(mono(t, result.logs.join("\n")));
    }
    let Some(response) = &result.response else {
        return content.into();
    };
    if let Some(sent) = &response.sent {
        content = content.push(request_sent(t, sent));
    }
    if response.is_binary {
        let size = format!("Binary, {} bytes", response.body_size);
        return content
            .push(section(t, "Response"))
            .push(plain(t, size))
            .into();
    }
    if response.body.is_empty() {
        return content.into();
    }
    let shown = rustman_core::text::head_capped(&response.body, BODY_SHOWN);
    let title = if shown.len() < response.body.len() || body_cut {
        "Response, its start"
    } else {
        "Response"
    };
    let copy = button(t, "Copy", Variant::Ghost, Size::Compact)
        .on_press(Message::Flows(crate::message::FlowMsg::BodyCopied));
    content
        .push(
            row![section(t, title), copy]
                .spacing(SPACE_MD)
                .align_y(iced::Alignment::Center),
        )
        .push(mono(t, shown))
        .into()
}

fn request_sent<'a>(t: &'static Tokens, sent: &'a SentRequest) -> Element<'a, Message> {
    let headers = sent.headers.iter().map(|header| {
        let value = if header.secret { MASK } else { &header.value };
        mono(t, format!("{}: {value}", header.name))
    });
    let mut content = column![section(t, "Request")]
        .extend(headers)
        .spacing(SPACE_XS);
    if !sent.body.is_empty() {
        let shown = rustman_core::text::head_capped(&sent.body, BODY_SHOWN);
        content = content.push(mono(t, shown));
    }
    content.into()
}
