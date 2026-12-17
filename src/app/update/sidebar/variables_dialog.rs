use iced::Task;
use rustman_core::store::Change;

use crate::app::AppState;
use crate::app::update::request::focus_cell;
use crate::domain::variable::{Variable, VariableKind};
use crate::message::{KvField, Message, VariablesDialogMsg};
use crate::state::sidebar::VariablesDialog;

pub(super) fn handle(state: &mut AppState, msg: VariablesDialogMsg) -> Task<Message> {
    match msg {
        VariablesDialogMsg::Opened(collection_id) => open(state, collection_id),
        VariablesDialogMsg::GlobalsOpened => {
            state.sidebar.context_menu = None;
            state.chrome.open_menu = None;
            state.sidebar.variables_dialog = Some(VariablesDialog {
                collection_id: None,
                rows: state.globals.clone(),
            });
        }
        VariablesDialogMsg::Saved => save(state),
        VariablesDialogMsg::Closed => state.sidebar.variables_dialog = None,
        edit => return edit_rows(state, edit),
    }
    Task::none()
}

fn open(state: &mut AppState, collection_id: String) {
    state.sidebar.context_menu = None;
    let Some(collection) = state.collections.iter().find(|c| c.id == collection_id) else {
        return;
    };
    state.sidebar.variables_dialog = Some(VariablesDialog {
        rows: collection.variables.clone(),
        collection_id: Some(collection_id),
    });
}

fn row_mut<'a>(rows: &'a mut [Variable], id: &str) -> Option<&'a mut Variable> {
    rows.iter_mut().find(|row| row.id == id)
}

fn edit_rows(state: &mut AppState, msg: VariablesDialogMsg) -> Task<Message> {
    let Some(dialog) = state.sidebar.variables_dialog.as_mut() else {
        return Task::none();
    };
    match msg {
        VariablesDialogMsg::Toggled(id) => {
            if let Some(row) = row_mut(&mut dialog.rows, &id) {
                row.enabled = !row.enabled;
            }
        }
        VariablesDialogMsg::KeyChanged(id, key) => {
            if let Some(row) = row_mut(&mut dialog.rows, &id) {
                row.key = key;
            }
        }
        VariablesDialogMsg::ValueChanged(id, value) => {
            if let Some(row) = row_mut(&mut dialog.rows, &id) {
                row.value = value;
            }
        }
        VariablesDialogMsg::CurrentChanged(id, current) => {
            if let Some(row) = row_mut(&mut dialog.rows, &id) {
                row.current = (!current.is_empty()).then_some(current);
            }
        }
        VariablesDialogMsg::KindToggled(id) => {
            if let Some(row) = row_mut(&mut dialog.rows, &id) {
                row.kind = match row.kind {
                    VariableKind::Default => VariableKind::Secret,
                    VariableKind::Secret => VariableKind::Default,
                };
            }
        }
        VariablesDialogMsg::Removed(id) => dialog.rows.retain(|row| row.id != id),
        VariablesDialogMsg::Appended(field, text) => {
            let mut row = Variable::new_empty();
            match field {
                KvField::Key => row.key = text,
                KvField::Value => row.value = text,
            }
            let focus = focus_cell(&row.id, field);
            dialog.rows.push(row);
            return focus;
        }
        VariablesDialogMsg::Opened(_)
        | VariablesDialogMsg::GlobalsOpened
        | VariablesDialogMsg::Saved
        | VariablesDialogMsg::Closed => {}
    }
    Task::none()
}

fn save(state: &mut AppState) {
    let Some(dialog) = state.sidebar.variables_dialog.take() else {
        return;
    };
    let rows: Vec<Variable> = dialog
        .rows
        .into_iter()
        .filter(|row| !row.key.trim().is_empty())
        .collect();
    let Some(collection_id) = dialog.collection_id else {
        state.globals = rows;
        state.write(vec![Change::PutGlobals(state.globals.clone())]);
        return;
    };
    let Some(collection) = state.collections.iter_mut().find(|c| c.id == collection_id) else {
        return;
    };
    collection.variables = rows;
    let changed = collection.clone();
    state.write(vec![Change::PutCollection(changed)]);
}

#[cfg(test)]
mod tests {
    use crate::message::{KvField, Message, SidebarMsg, VariablesDialogMsg};

    fn send(state: &mut crate::app::AppState, msg: VariablesDialogMsg) {
        let _ =
            crate::app::update::update(state, Message::Sidebar(SidebarMsg::VariablesDialog(msg)));
    }

    fn state_with_collection() -> (crate::app::AppState, crate::test_support::TempDir, String) {
        let dir = crate::test_support::TempDir::new("variables-dialog");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let collection = crate::domain::collection::Collection::new("API".into());
        let id = collection.id.clone();
        state.collections.push(collection);
        (state, dir, id)
    }

    #[test]
    fn rows_are_typed_edited_and_saved_without_blank_keys() {
        let (mut state, _dir, id) = state_with_collection();
        send(&mut state, VariablesDialogMsg::Opened(id));
        send(
            &mut state,
            VariablesDialogMsg::Appended(KvField::Key, "base_url".into()),
        );
        let row = state.sidebar.variables_dialog.as_ref().unwrap().rows[0]
            .id
            .clone();
        send(
            &mut state,
            VariablesDialogMsg::ValueChanged(row, "https://a.test".into()),
        );
        send(
            &mut state,
            VariablesDialogMsg::Appended(KvField::Value, "orphan value".into()),
        );
        assert_eq!(
            state.sidebar.variables_dialog.as_ref().unwrap().rows.len(),
            2
        );

        send(&mut state, VariablesDialogMsg::Saved);

        assert!(state.sidebar.variables_dialog.is_none());
        let saved = &state.collections[0].variables;
        assert_eq!(saved.len(), 1, "the row with no key is dropped");
        assert_eq!(
            (saved[0].key.as_str(), saved[0].value.as_str()),
            ("base_url", "https://a.test")
        );
    }

    #[test]
    fn a_variable_can_be_made_secret_and_given_a_current_value() {
        let (mut state, _dir, id) = state_with_collection();
        send(&mut state, VariablesDialogMsg::Opened(id));
        send(
            &mut state,
            VariablesDialogMsg::Appended(KvField::Key, "token".into()),
        );
        let row = state.sidebar.variables_dialog.as_ref().unwrap().rows[0]
            .id
            .clone();
        send(
            &mut state,
            VariablesDialogMsg::ValueChanged(row.clone(), "initial".into()),
        );
        send(&mut state, VariablesDialogMsg::KindToggled(row.clone()));
        send(
            &mut state,
            VariablesDialogMsg::CurrentChanged(row.clone(), "mine".into()),
        );
        send(&mut state, VariablesDialogMsg::Saved);

        let saved = &state.collections[0].variables[0];
        assert_eq!(saved.kind, crate::domain::variable::VariableKind::Secret);
        assert_eq!(
            (saved.value.as_str(), saved.current.as_deref()),
            ("initial", Some("mine"))
        );

        let collection_id = state.collections[0].id.clone();
        send(&mut state, VariablesDialogMsg::Opened(collection_id));
        send(
            &mut state,
            VariablesDialogMsg::CurrentChanged(row, String::new()),
        );
        send(&mut state, VariablesDialogMsg::Saved);
        assert_eq!(
            state.collections[0].variables[0].current, None,
            "an empty current value means use the initial one"
        );
    }

    #[test]
    fn closing_discards_edits_and_a_toggle_flips_one_row() {
        let (mut state, _dir, id) = state_with_collection();
        send(&mut state, VariablesDialogMsg::Opened(id));
        send(
            &mut state,
            VariablesDialogMsg::Appended(KvField::Key, "a".into()),
        );
        let row = state.sidebar.variables_dialog.as_ref().unwrap().rows[0]
            .id
            .clone();
        send(&mut state, VariablesDialogMsg::Toggled(row));
        assert!(!state.sidebar.variables_dialog.as_ref().unwrap().rows[0].enabled);

        send(&mut state, VariablesDialogMsg::Closed);

        assert!(state.sidebar.variables_dialog.is_none());
        assert!(state.collections[0].variables.is_empty());
    }

    #[test]
    fn the_open_dialog_builds_its_view() {
        let (mut state, _dir, id) = state_with_collection();
        send(&mut state, VariablesDialogMsg::Opened(id));
        send(
            &mut state,
            VariablesDialogMsg::Appended(KvField::Key, "base_url".into()),
        );
        assert!(state.modal_open());
        std::hint::black_box(crate::ui::layout::view(&state));
    }

    #[test]
    fn globals_are_edited_saved_and_used_under_the_collection() {
        let (mut state, _dir, _id) = state_with_collection();
        send(&mut state, VariablesDialogMsg::GlobalsOpened);
        send(
            &mut state,
            VariablesDialogMsg::Appended(KvField::Key, "tenant".into()),
        );
        let row = state.sidebar.variables_dialog.as_ref().unwrap().rows[0]
            .id
            .clone();
        send(
            &mut state,
            VariablesDialogMsg::ValueChanged(row, "acme".into()),
        );
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, VariablesDialogMsg::Saved);

        assert_eq!(state.globals.len(), 1);
        assert!(
            state.collections[0].variables.is_empty(),
            "the collection is untouched"
        );
        let scope = state.effective_env().expect("globals alone make a scope");
        assert_eq!(scope.variables["tenant"], "acme");

        send(&mut state, VariablesDialogMsg::GlobalsOpened);
        assert_eq!(
            state.sidebar.variables_dialog.as_ref().unwrap().rows.len(),
            1
        );
    }

    #[test]
    fn opening_an_unknown_collection_does_nothing() {
        let (mut state, _dir, _id) = state_with_collection();
        send(&mut state, VariablesDialogMsg::Opened("missing".into()));
        assert!(state.sidebar.variables_dialog.is_none());
    }
}
