use iced::widget::{Space, column, text_editor};
use iced::{Element, Length};

use crate::app::AppState;
use crate::message::{HelpOrigin, Message, ScriptHelpMsg, ScriptsDialogMsg, SidebarMsg};
use crate::state::sidebar::AuthTarget;
use crate::ui::settings::script_editor;
use crate::ui::theme::SPACE_LG;

use super::{Dialog, WIDE, cancel, confirm, paragraph, title};

const EDITOR_HEIGHT: f32 = 170.0;
const EXPLAINER: &str = "JavaScript with the pm API, as in Postman. Pre-request runs before each request in scope and post-response runs after its response, \
after any global script and before the scripts of the folders and requests below.";

fn send(msg: ScriptsDialogMsg) -> Message {
    Message::Sidebar(SidebarMsg::ScriptsDialog(msg))
}

pub(in crate::ui::layout) fn scripts_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(dialog) = &state.sidebar.scripts_dialog else {
        return Space::new().into();
    };
    let name = match &dialog.target {
        AuthTarget::Collection(id) => state
            .collections
            .iter()
            .find(|c| &c.id == id)
            .map(|c| c.name.as_str()),
        AuthTarget::Group(id) => state
            .groups
            .iter()
            .find(|g| &g.id == id)
            .map(|g| g.name.as_str()),
    }
    .unwrap_or_default();
    let body = column![
        paragraph(t, EXPLAINER),
        Space::new().height(SPACE_LG),
        script_editor(
            t,
            "Pre-request",
            EDITOR_HEIGHT,
            text_editor(&dialog.pre_request)
                .on_action(|a| send(ScriptsDialogMsg::PreRequestEdited(a))),
        ),
        Space::new().height(SPACE_LG),
        script_editor(
            t,
            "Post-response",
            EDITOR_HEIGHT,
            text_editor(&dialog.test).on_action(|a| send(ScriptsDialogMsg::TestEdited(a))),
        ),
    ]
    .width(Length::Fill);
    Dialog {
        width: WIDE,
        title: title(t, "Scripts"),
        subtitle: Some(paragraph(t, name)),
        body: body.into(),
        footer: vec![
            cancel(
                t,
                "Help",
                Message::Sidebar(SidebarMsg::ScriptHelp(ScriptHelpMsg::Opened(
                    HelpOrigin::ScriptsDialog,
                ))),
            ),
            cancel(t, "Cancel", send(ScriptsDialogMsg::Closed)),
            confirm(t, "Save", send(ScriptsDialogMsg::Saved)),
        ],
        dismiss: send(ScriptsDialogMsg::Closed),
    }
    .view(t)
}
