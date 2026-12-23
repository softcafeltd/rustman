use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Element, Length, Padding};
use rustman_core::script_snippets::{GUIDE, Phase, SNIPPETS, Snippet};

use crate::app::AppState;
use crate::message::{HelpOrigin, Message, ScriptHelpMsg, SidebarMsg};
use crate::ui::components::Surface;
use crate::ui::components::button::{Size, Variant, button_on};
use crate::ui::components::scroll;
use crate::ui::theme::{
    LINE_MD, LINE_SM, MONO, SPACE_LG, SPACE_MD, SPACE_XL, SPACE_XS, TEXT_MD, TEXT_SM, Tokens,
    UI_FONT_MEDIUM, line,
};

use super::{Dialog, WIDE, cancel, panel, title};

const BODY_HEIGHT: f32 = 440.0;

fn send(msg: ScriptHelpMsg) -> Message {
    Message::Sidebar(SidebarMsg::ScriptHelp(msg))
}

fn phase_label(phase: Phase) -> &'static str {
    match phase {
        Phase::PreRequest => "Pre-request",
        Phase::PostResponse => "Post-response",
        Phase::Both => "Pre-request or post-response",
    }
}

fn guide<'a>(t: &'a Tokens) -> Element<'a, Message> {
    let mut blocks = column![].spacing(SPACE_LG);
    for block in GUIDE {
        blocks = blocks.push(
            column![
                text(block.heading)
                    .size(TEXT_MD)
                    .font(UI_FONT_MEDIUM)
                    .color(t.text),
                text(block.text)
                    .size(TEXT_SM)
                    .line_height(line(LINE_MD))
                    .color(t.on_raised.text_muted),
            ]
            .spacing(SPACE_XS),
        );
    }
    blocks.into()
}

fn insert_button<'a>(
    t: &'a Tokens,
    label: &'static str,
    index: usize,
    post_response: bool,
) -> Element<'a, Message> {
    button_on(t, Surface::Raised, label, Variant::Secondary, Size::Regular)
        .on_press(send(ScriptHelpMsg::Insert {
            snippet: index,
            post_response,
        }))
        .into()
}

fn snippet_card<'a>(
    t: &'a Tokens,
    index: usize,
    snippet: &'a Snippet,
    in_flow: bool,
) -> Element<'a, Message> {
    let code = panel(
        t,
        container(
            text(snippet.code)
                .size(TEXT_SM)
                .line_height(line(LINE_SM))
                .font(MONO)
                .color(t.text),
        )
        .padding(SPACE_MD)
        .width(Length::Fill),
    );
    let mut actions = row![].spacing(SPACE_MD).align_y(Alignment::Center);
    if in_flow {
        actions = actions.push(insert_button(t, "Insert", index, false));
    } else if snippet.phase.runs_before_request() {
        actions = actions.push(insert_button(t, "Insert in Pre-request", index, false));
    }
    if !in_flow && snippet.phase.runs_after_response() {
        actions = actions.push(insert_button(t, "Insert in Post-response", index, true));
    }
    column![
        row![
            text(snippet.title)
                .size(TEXT_MD)
                .font(UI_FONT_MEDIUM)
                .color(t.text),
            Space::new().width(Length::Fill),
            (!in_flow).then(|| {
                text(phase_label(snippet.phase))
                    .size(TEXT_SM)
                    .color(t.on_raised.text_muted)
            }),
        ]
        .align_y(Alignment::Center),
        text(snippet.note)
            .size(TEXT_SM)
            .color(t.on_raised.text_muted),
        code,
        actions,
    ]
    .spacing(SPACE_XS + 2.0)
    .into()
}

pub(in crate::ui::layout) fn script_help_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let mut snippets = column![
        text("Examples")
            .size(TEXT_MD)
            .font(UI_FONT_MEDIUM)
            .color(t.text)
    ]
    .spacing(SPACE_XL);
    let in_flow = state.sidebar.script_help == Some(HelpOrigin::Flow);
    for (index, snippet) in SNIPPETS.iter().enumerate() {
        if in_flow && !snippet.works_alone() {
            continue;
        }
        snippets = snippets.push(snippet_card(t, index, snippet, in_flow));
    }
    let content = column![guide(t), snippets]
        .spacing(SPACE_XL)
        .padding(Padding {
            right: SPACE_LG,
            ..Padding::ZERO
        });
    Dialog {
        width: WIDE,
        title: title(t, "Writing scripts"),
        subtitle: None,
        body: container(scroll::vertical(t, content))
            .height(BODY_HEIGHT)
            .width(Length::Fill)
            .into(),
        footer: vec![cancel(t, "Close", send(ScriptHelpMsg::Closed))],
        dismiss: send(ScriptHelpMsg::Closed),
    }
    .view(t)
}
