//! The Params tab: a key-value table kept in sync with the URL's query.

use iced::Element;
use iced::widget::{column, container, text};

use crate::message::{Message, RequestMsg};
use crate::state::tabs::RequestTabState;
use crate::state::var_card::{param_field, param_key_field};
use crate::ui::components::kv_table::{Actions, Row, kv_table};
use crate::ui::components::scroll;
use crate::ui::request::var_card::Vars;
use crate::ui::theme::{SPACE_LG, TEXT_SM, Tokens};
use crate::ui::widgets::kv_table as bulk;
use crate::ui::widgets::var_hover::Overdraw;

const PATH_HEADING: &str = "Path variables: values for the :name segments of the URL.";
const HELP: &str =
    "Query parameters stay in sync with the URL. Type ?key=value there, or add a row here.";

const ACTIONS: Actions<Message> = Actions {
    toggle: |i| Message::Request(RequestMsg::ParamToggled(i)),
    key: |i, s| Message::Request(RequestMsg::ParamKeyChanged(i, s)),
    value: |i, s| Message::Request(RequestMsg::ParamValueChanged(i, s)),
    description: Some(|i, s| Message::Request(RequestMsg::ParamDescriptionChanged(i, s))),
    description_hint: "Description",
    remove: Some(|i| Message::Request(RequestMsg::ParamRemoved(i))),
    append: Some(|field, s| Message::Request(RequestMsg::ParamAppended(field, s))),
};

const PATH_ACTIONS: Actions<Message> = Actions {
    toggle: |i| Message::Request(RequestMsg::PathVariableToggled(i)),
    key: |_, _| Message::Request(RequestMsg::Noop),
    value: |i, s| Message::Request(RequestMsg::PathVariableValueChanged(i, s)),
    description: Some(|i, s| Message::Request(RequestMsg::PathVariableDescriptionChanged(i, s))),
    description_hint: "Description",
    remove: None,
    append: None,
};

pub fn view<'a>(tab: &'a RequestTabState, vars: Vars<'a>, t: &'a Tokens) -> Element<'a, Message> {
    if let Some(content) = &tab.params_bulk {
        return bulk::bulk_panel(
            content,
            |a| Message::Request(RequestMsg::ParamsBulkEdited(a)),
            Message::Request(RequestMsg::ParamsBulkToggle),
        );
    }
    let rows = tab
        .params
        .iter()
        .map(|p| {
            let vars = vars.clone();
            let key_overdraw = Overdraw::default();
            let value_overdraw = Overdraw::default();
            Row {
                id: p.id.as_str(),
                enabled: p.enabled,
                key: p.key.as_str(),
                value: p.value.as_str(),
                description: p.description.as_str(),
                key_locked: false,
                masked: false,
                suffix: None,
                key_overdraw: Some(key_overdraw.clone()),
                value_overdraw: Some(value_overdraw.clone()),
                wrap_key: Some(Box::new({
                    let vars = vars.clone();
                    move |cell| {
                        let text = vars.value_text(&p.key, key_overdraw);
                        vars.wrap(cell, param_key_field(&p.id), text)
                    }
                })),
                wrap_value: Some(Box::new(move |cell| {
                    let text = vars.value_text(&p.value, value_overdraw);
                    vars.wrap(cell, param_field(&p.id), text)
                })),
            }
        })
        .collect();
    let query = kv_table(t, rows, ACTIONS, "Add parameter", Some(HELP));
    if tab.path_variables.is_empty() {
        return scroll::vertical(t, query).into();
    }
    let path_rows = tab
        .path_variables
        .iter()
        .map(|p| Row {
            id: p.id.as_str(),
            enabled: p.enabled,
            key: p.key.as_str(),
            value: p.value.as_str(),
            description: p.description.as_str(),
            key_locked: true,
            masked: false,
            suffix: None,
            key_overdraw: None,
            value_overdraw: None,
            wrap_key: None,
            wrap_value: None,
        })
        .collect();
    let path = kv_table(t, path_rows, PATH_ACTIONS, "", None);
    let heading = container(text(PATH_HEADING).size(TEXT_SM).color(t.text_muted)).padding(SPACE_LG);
    scroll::vertical(t, column![query, heading, path]).into()
}
