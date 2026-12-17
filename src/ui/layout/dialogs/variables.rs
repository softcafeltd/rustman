use iced::widget::{Space, column};
use iced::{Element, Length};

use crate::app::AppState;
use crate::domain::variable::VariableKind;
use crate::message::{Message, SidebarMsg, VariablesDialogMsg};
use crate::ui::components::icon_button::{IconSize, icon_button_toggled};
use crate::ui::components::kv_table::{Actions, Row, kv_table};
use crate::ui::components::{scroll, tooltip};
use crate::ui::icons;
use crate::ui::theme::{SPACE_LG, TEXT_SM};

use super::{Dialog, WIDE, cancel, confirm, panel, paragraph, title};

const TABLE_HEIGHT: f32 = 280.0;
const HELP: &str = "No variables yet. Type a name in the empty row to add one.";
const EXPLAINER: &str = "Every request in this collection can use these as {{name}}. The initial value is saved with the collection and exported. \
A current value stays on this machine and is used instead when set. A secret is hidden here and left out of shared files. \
A variable with the same name in the active environment wins.";

const GLOBALS_EXPLAINER: &str = "Every request in every collection can use these as {{name}}, and scripts read and set them with pm.globals. They stay on this machine and are not exported or committed. A collection or environment variable with the same name wins.";

fn send(msg: VariablesDialogMsg) -> Message {
    Message::Sidebar(SidebarMsg::VariablesDialog(msg))
}

const ACTIONS: Actions<Message> = Actions {
    toggle: |id| send(VariablesDialogMsg::Toggled(id)),
    key: |id, text| send(VariablesDialogMsg::KeyChanged(id, text)),
    value: |id, text| send(VariablesDialogMsg::ValueChanged(id, text)),
    description: Some(|id, text| send(VariablesDialogMsg::CurrentChanged(id, text))),
    description_hint: "Current value",
    remove: Some(|id| send(VariablesDialogMsg::Removed(id))),
    append: Some(|field, text| send(VariablesDialogMsg::Appended(field, text))),
};

pub(in crate::ui::layout) fn variables_dialog(state: &AppState) -> Element<'_, Message> {
    let t = state.tokens();
    let Some(dialog) = &state.sidebar.variables_dialog else {
        return Space::new().into();
    };
    let (heading, subtitle, explainer) = match &dialog.collection_id {
        Some(id) => (
            "Variables",
            state
                .collections
                .iter()
                .find(|c| &c.id == id)
                .map_or("", |c| c.name.as_str()),
            EXPLAINER,
        ),
        None => ("Global variables", "Every collection", GLOBALS_EXPLAINER),
    };
    let rows = dialog
        .rows
        .iter()
        .map(|row| {
            let secret = row.kind == VariableKind::Secret;
            let toggle =
                icon_button_toggled(t, icons::lock().size(TEXT_SM), IconSize::Small, secret)
                    .on_press(send(VariablesDialogMsg::KindToggled(row.id.clone())));
            let label = if secret {
                "Secret: shown as dots, left out of shared files"
            } else {
                "Make this a secret"
            };
            Row {
                id: row.id.as_str(),
                enabled: row.enabled,
                key: row.key.as_str(),
                value: row.value.as_str(),
                description: row.current.as_deref().unwrap_or_default(),
                key_locked: false,
                masked: secret,
                suffix: Some(tooltip(t, toggle, label, None)),
                key_overdraw: None,
                value_overdraw: None,
                wrap_key: None,
                wrap_value: None,
            }
        })
        .collect();
    let table = panel(
        t,
        scroll::vertical(t, kv_table(t, rows, ACTIONS, "Add variable", Some(HELP))),
    )
    .height(TABLE_HEIGHT);
    Dialog {
        width: WIDE,
        title: title(t, heading),
        subtitle: Some(paragraph(t, subtitle)),
        body: column![
            paragraph(t, explainer),
            Space::new().height(SPACE_LG),
            table
        ]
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
