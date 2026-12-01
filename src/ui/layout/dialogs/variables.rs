use iced::widget::{Space, column};
use iced::{Element, Length};

use crate::app::AppState;
use crate::message::{Message, SidebarMsg, VariablesDialogMsg};
use crate::ui::components::kv_table::{Actions, Row, kv_table};
use crate::ui::components::scroll;
use crate::ui::theme::SPACE_LG;

use super::{Dialog, WIDE, cancel, confirm, panel, paragraph, title};

const TABLE_HEIGHT: f32 = 280.0;
const HELP: &str = "No variables yet. Type a name in the empty row to add one.";
const EXPLAINER: &str =
    "Every request in this collection can use these as {{name}}. A variable with the same name in the active environment wins.";

fn send(msg: VariablesDialogMsg) -> Message {
    Message::Sidebar(SidebarMsg::VariablesDialog(msg))
}

const ACTIONS: Actions<Message> = Actions {
    toggle: |id| send(VariablesDialogMsg::Toggled(id)),
    key: |id, text| send(VariablesDialogMsg::KeyChanged(id, text)),
    value: |id, text| send(VariablesDialogMsg::ValueChanged(id, text)),
    remove: |id| send(VariablesDialogMsg::Removed(id)),
    append: |field, text| send(VariablesDialogMsg::Appended(field, text)),
};

pub(in crate::ui::layout) fn variables_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(dialog) = &state.sidebar.variables_dialog else {
        return Space::new().into();
    };
    let collection_name = state
        .collections
        .iter()
        .find(|c| c.id == dialog.collection_id)
        .map_or("", |c| c.name.as_str());
    let rows = dialog
        .rows
        .iter()
        .map(|row| Row {
            id: row.id.as_str(),
            enabled: row.enabled,
            key: row.key.as_str(),
            value: row.value.as_str(),
            suffix: None,
        })
        .collect();
    let table = panel(t, scroll::vertical(t, kv_table(t, rows, ACTIONS, "Add variable", Some(HELP)))).height(TABLE_HEIGHT);
    Dialog {
        width: WIDE,
        title: title(t, "Variables"),
        subtitle: Some(paragraph(t, collection_name)),
        body: column![paragraph(t, EXPLAINER), Space::new().height(SPACE_LG), table]
            .width(Length::Fill)
            .into(),
        footer: vec![
            cancel(t, "Cancel", send(VariablesDialogMsg::Closed)),
            confirm(t, "Save", send(VariablesDialogMsg::Saved)),
        ],
        dismiss: send(VariablesDialogMsg::Closed),
    }
    .view(t)
}
