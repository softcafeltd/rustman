use iced::Task;
use rustman_core::script_chain::{read_scripts, write_scripts};
use rustman_core::store::Change;

use crate::app::AppState;
use crate::message::{Message, ScriptsDialogMsg, SidebarMsg};
use crate::state::sidebar::{AuthTarget, ScriptsDialog};
use crate::state::tabs::make_code_editor;

fn sent(msg: ScriptsDialogMsg) -> Message {
    Message::Sidebar(SidebarMsg::ScriptsDialog(msg))
}

pub(super) fn handle(state: &mut AppState, msg: ScriptsDialogMsg) -> Task<Message> {
    match msg {
        ScriptsDialogMsg::Opened(target) => open(state, target),
        ScriptsDialogMsg::PreRequestEdited(action) => {
            if let Some(dialog) = state.sidebar.scripts_dialog.as_mut() {
                return dialog
                    .pre_request
                    .update(&action)
                    .map(|m| sent(ScriptsDialogMsg::PreRequestEdited(m)));
            }
        }
        ScriptsDialogMsg::TestEdited(action) => {
            if let Some(dialog) = state.sidebar.scripts_dialog.as_mut() {
                return dialog
                    .test
                    .update(&action)
                    .map(|m| sent(ScriptsDialogMsg::TestEdited(m)));
            }
        }
        ScriptsDialogMsg::Saved => save(state),
        ScriptsDialogMsg::Closed => state.sidebar.scripts_dialog = None,
    }
    Task::none()
}

fn collection_of_group<'a>(state: &'a AppState, group_id: &str) -> Option<&'a str> {
    let mut current = state.groups.iter().find(|g| g.id == group_id)?;
    for _ in 0..=state.groups.len() {
        if current.parent_is_collection {
            return Some(current.parent_id.as_str());
        }
        current = state.groups.iter().find(|g| g.id == current.parent_id)?;
    }
    None
}

fn owner(state: &AppState, target: &AuthTarget) -> Option<(String, Option<String>)> {
    match target {
        AuthTarget::Collection(id) => Some((id.clone(), None)),
        AuthTarget::Group(id) => {
            collection_of_group(state, id).map(|c| (c.to_owned(), Some(id.clone())))
        }
    }
}

fn open(state: &mut AppState, target: AuthTarget) {
    state.sidebar.context_menu = None;
    let Some((collection_id, group_id)) = owner(state, &target) else {
        return;
    };
    let Some(collection) = state.collections.iter().find(|c| c.id == collection_id) else {
        return;
    };
    let (pre_request, test) = read_scripts(collection, group_id.as_deref());
    state.sidebar.scripts_dialog = Some(ScriptsDialog {
        target,
        pre_request: make_code_editor(&pre_request, "js"),
        test: make_code_editor(&test, "js"),
    });
}

fn save(state: &mut AppState) {
    let Some(dialog) = state.sidebar.scripts_dialog.take() else {
        return;
    };
    let Some((collection_id, group_id)) = owner(state, &dialog.target) else {
        return;
    };
    let Some(collection) = state.collections.iter_mut().find(|c| c.id == collection_id) else {
        return;
    };
    write_scripts(
        collection,
        group_id.as_deref(),
        dialog.pre_request.content().trim_end(),
        dialog.test.content().trim_end(),
    );
    let changed = collection.clone();
    state.write(vec![Change::PutCollection(changed)]);
}

#[cfg(test)]
mod tests {
    use crate::domain::group::Group;
    use crate::message::{Message, ScriptsDialogMsg, SidebarMsg};
    use crate::state::sidebar::AuthTarget;

    fn send(state: &mut crate::app::AppState, msg: ScriptsDialogMsg) {
        let _ = crate::app::update::update(state, Message::Sidebar(SidebarMsg::ScriptsDialog(msg)));
    }

    fn type_text(text: &str) -> iced_code_editor::Message {
        iced_code_editor::Message::Paste(text.to_owned())
    }

    fn state_with_tree() -> (
        crate::app::AppState,
        crate::test_support::TempDir,
        String,
        String,
    ) {
        let dir = crate::test_support::TempDir::new("scripts-dialog");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let collection = crate::domain::collection::Collection::new("API".into());
        let collection_id = collection.id.clone();
        state.collections.push(collection);
        let group = Group::new(collection_id.clone(), true, "Admin".into(), 0);
        let group_id = group.id.clone();
        state.groups.push(group);
        (state, dir, collection_id, group_id)
    }

    #[test]
    fn collection_and_folder_scripts_are_saved_and_read_back() {
        let (mut state, _dir, collection_id, group_id) = state_with_tree();
        send(
            &mut state,
            ScriptsDialogMsg::Opened(AuthTarget::Collection(collection_id.clone())),
        );
        send(
            &mut state,
            ScriptsDialogMsg::PreRequestEdited(type_text("pm.variables.set('a', 1);")),
        );
        send(&mut state, ScriptsDialogMsg::Saved);
        assert!(state.sidebar.scripts_dialog.is_none());

        send(
            &mut state,
            ScriptsDialogMsg::Opened(AuthTarget::Group(group_id.clone())),
        );
        send(
            &mut state,
            ScriptsDialogMsg::TestEdited(type_text("pm.test('ok', () => {});")),
        );
        send(&mut state, ScriptsDialogMsg::Saved);

        let collection = &state.collections[0];
        let pre = rustman_core::script_chain::build_chain(
            "",
            collection,
            &state.groups,
            Some(&group_id),
            rustman_core::script_chain::Listen::PreRequest,
        );
        assert_eq!(pre.scripts.len(), 2, "global (blank) and collection");
        let test = rustman_core::script_chain::build_chain(
            "",
            collection,
            &state.groups,
            Some(&group_id),
            rustman_core::script_chain::Listen::Test,
        );
        assert_eq!(test.scripts.len(), 2, "global (blank) and folder");

        send(
            &mut state,
            ScriptsDialogMsg::Opened(AuthTarget::Collection(collection_id)),
        );
        let dialog = state.sidebar.scripts_dialog.as_ref().unwrap();
        assert_eq!(
            dialog.pre_request.content().trim_end(),
            "pm.variables.set('a', 1);"
        );
        assert_eq!(dialog.test.content().trim(), "");
    }

    #[test]
    fn closing_discards_and_the_open_dialog_builds_its_view() {
        let (mut state, _dir, collection_id, _group_id) = state_with_tree();
        send(
            &mut state,
            ScriptsDialogMsg::Opened(AuthTarget::Collection(collection_id)),
        );
        send(
            &mut state,
            ScriptsDialogMsg::PreRequestEdited(type_text("x();")),
        );
        assert!(state.modal_open());
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, ScriptsDialogMsg::Closed);
        assert!(state.collections[0].passthrough.root.is_empty());
    }
}
