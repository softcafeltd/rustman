use iced::widget::column;
use iced::{Element, Length};
use rustman_core::script_snippets::Phase;

use crate::message::{HelpOrigin, Message, RequestMsg};
use crate::state::tabs::RequestTabState;
use crate::ui::components::hairline;
use crate::ui::components::script_editor::script_editor;
use crate::ui::theme::Tokens;

pub fn view<'a>(tab: &'a RequestTabState, t: &'a Tokens) -> Element<'a, Message> {
    column![
        script_editor(
            t,
            Phase::PreRequest,
            HelpOrigin::RequestTab,
            &tab.pre_request_editor,
            |m| Message::Request(RequestMsg::PreRequestScriptEdited(m)),
        ),
        hairline(t),
        script_editor(
            t,
            Phase::PostResponse,
            HelpOrigin::RequestTab,
            &tab.test_editor,
            |m| Message::Request(RequestMsg::TestScriptEdited(m)),
        ),
    ]
    .height(Length::Fill)
    .into()
}
