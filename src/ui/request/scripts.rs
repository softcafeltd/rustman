use iced::{
    Element, Length,
    widget::{Space, column, container, row, text},
};

use crate::{
    message::{HelpOrigin, Message, RequestMsg, ScriptHelpMsg, SidebarMsg},
    state::tabs::RequestTabState,
    ui::{
        components::button::{Size, Variant, button},
        styles,
        theme::Palette,
    },
};

pub fn view(tab: &RequestTabState) -> Element<'_, Message> {
    let pre_request: Element<Message> = tab
        .pre_request_editor
        .view()
        .map(|m| Message::Request(RequestMsg::PreRequestScriptEdited(m)));
    let test: Element<Message> = tab
        .test_editor
        .view()
        .map(|m| Message::Request(RequestMsg::TestScriptEdited(m)));

    column![
        script_section_header(
            "Pre-request Script",
            "JavaScript, runs before each request · pm.environment, pm.request",
            true
        ),
        container(pre_request).height(Length::FillPortion(1)),
        script_section_header(
            "Post-response Script",
            "JavaScript, runs after the response · pm.test, pm.expect, pm.response",
            true
        ),
        container(test).height(Length::FillPortion(1)),
    ]
    .spacing(0)
    .height(Length::Fill)
    .into()
}

fn script_section_header<'a>(
    title: &'a str,
    hint: &'a str,
    with_help: bool,
) -> Element<'a, Message> {
    let mut header = row![
        text(title).size(11).color(Palette::text_muted()),
        Space::new().width(Length::Fill),
        text(hint).size(10).color(Palette::text_subtle()),
    ];
    if with_help {
        header = header.push(
            button(Palette::tokens(), "Help", Variant::Ghost, Size::Compact).on_press(
                Message::Sidebar(SidebarMsg::ScriptHelp(ScriptHelpMsg::Opened(
                    HelpOrigin::RequestTab,
                ))),
            ),
        );
    }
    container(header.align_y(iced::Alignment::Center).padding([4, 10]))
        .style(styles::section_header)
        .width(Length::Fill)
        .into()
}
