use iced::widget::{column, container, row, text};
use iced::{Alignment, Background, Border, Element, Length, Padding};
use iced_code_editor::CodeEditor;
use rustman_core::script_snippets::Phase;

use crate::message::{HelpOrigin, Message, ScriptHelpMsg, SidebarMsg};
use crate::ui::components::button::{Size, Variant, button};
use crate::ui::components::hairline;
use crate::ui::theme::{
    CONTROL_LG, HAIRLINE, RADIUS_SM, SPACE_LG, SPACE_MD, SPACE_XS, TEXT_CAPTION, TEXT_SM, Tokens,
    UI_FONT_MEDIUM,
};

pub const HELP_ID: &str = "script-help";

const fn heading(phase: Phase) -> &'static str {
    match phase {
        Phase::PreRequest => "Pre-request",
        Phase::PostResponse => "Post-response",
        Phase::Both => "Script",
    }
}

const fn hint(phase: Phase) -> &'static str {
    match phase {
        Phase::PreRequest => "Runs before the request, with pm.environment and pm.request",
        Phase::PostResponse => "Runs after the response, with pm.test, pm.expect and pm.response",
        Phase::Both => "Runs with pm.environment",
    }
}

fn header<'a>(t: &'a Tokens, phase: Phase, origin: HelpOrigin) -> Element<'a, Message> {
    let help = button(t, "Help", Variant::Ghost, Size::Compact).on_press(Message::Sidebar(
        SidebarMsg::ScriptHelp(ScriptHelpMsg::Opened(origin)),
    ));
    row![
        text(heading(phase))
            .size(TEXT_SM)
            .font(UI_FONT_MEDIUM)
            .color(t.text),
        container(
            text(hint(phase))
                .size(TEXT_CAPTION)
                .color(t.text_muted)
                .wrapping(text::Wrapping::None)
        )
        .width(Length::Fill)
        .clip(true),
        container(help).id(HELP_ID),
    ]
    .spacing(SPACE_MD)
    .padding(Padding {
        left: SPACE_LG,
        right: SPACE_XS,
        ..Padding::ZERO
    })
    .height(CONTROL_LG)
    .align_y(Alignment::Center)
    .into()
}

/// One script with its title, what it runs with, and Help. Fills its place.
pub fn script_editor<'a>(
    t: &'a Tokens,
    phase: Phase,
    origin: HelpOrigin,
    editor: &'a CodeEditor,
    on_edit: impl Fn(iced_code_editor::Message) -> Message + 'a,
) -> Element<'a, Message> {
    column![
        header(t, phase, origin),
        hairline(t),
        container(editor.view().map(on_edit)).height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

/// A script editor as a field `height` tall, for dialogs and panels.
pub fn framed<'a>(
    t: &'a Tokens,
    height: f32,
    editor: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(editor)
        .padding(Padding {
            bottom: RADIUS_SM,
            ..Padding::new(HAIRLINE)
        })
        .width(Length::Fill)
        .height(height)
        .style(move |_| container::Style {
            background: Some(Background::Color(t.canvas)),
            border: Border {
                color: t.border_strong,
                width: HAIRLINE,
                radius: RADIUS_SM.into(),
            },
            ..container::Style::default()
        })
        .into()
}
