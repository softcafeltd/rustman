use std::collections::HashSet;

use iced::Task;
use rustman_core::bulk;
use rustman_core::domain::collection::SavedRequest;
use rustman_core::store::Change;

use super::{delete, tree};
use crate::app::AppState;
use crate::app::tree as workspace;
use crate::message::{BulkMsg, Message, RunnerMsg};
use crate::state::sidebar::DropTarget;
use crate::ui::sidebar::collections::model::{self, RowKind};

pub(super) fn handle(state: &mut AppState, msg: BulkMsg) -> Task<Message> {
    match msg {
        BulkMsg::Cleared => clear(state),
        BulkMsg::HeaderNameChanged(text) => state.sidebar.bulk_header_name = text,
        BulkMsg::HeaderValueChanged(text) => state.sidebar.bulk_header_value = text,
        BulkMsg::Delete => return delete::delete_requests(state, &selected_ids(state)),
        BulkMsg::Duplicate => duplicate(state),
        BulkMsg::MoveTo {
            parent_id,
            parent_is_collection,
        } => move_to(state, &parent_id, parent_is_collection),
        BulkMsg::SetHeader => {
            let (name, value) = (
                state.sidebar.bulk_header_name.clone(),
                state.sidebar.bulk_header_value.clone(),
            );
            edit_selected(state, "header", |requests| {
                bulk::set_header(requests, &name, &value)
            });
        }
        BulkMsg::RemoveHeader => {
            let name = state.sidebar.bulk_header_name.clone();
            edit_selected(state, "header", |requests| {
                bulk::remove_header(requests, &name)
            });
        }
        BulkMsg::InheritAuth => edit_selected(state, "auth", bulk::inherit_auth),
        BulkMsg::Run => {
            return Task::done(Message::Runner(RunnerMsg::OpenedSelected(selected_ids(
                state,
            ))));
        }
        BulkMsg::Export => return crate::app::update::export_requests(state, &selected_ids(state)),
    }
    Task::none()
}

pub(super) fn clear(state: &mut AppState) {
    state.sidebar.selection.clear();
    state.sidebar.selection_anchor = None;
}

pub(super) fn forget(state: &mut AppState, removed: &HashSet<String>) {
    state.sidebar.selection.retain(|id| !removed.contains(id));
    if state
        .sidebar
        .selection_anchor
        .as_ref()
        .is_some_and(|id| removed.contains(id))
    {
        state.sidebar.selection_anchor = None;
    }
}

pub(super) fn selected_ids(state: &AppState) -> Vec<String> {
    let mut ids: Vec<String> = state.sidebar.selection.clone();
    let order: Vec<String> = request_rows(state);
    ids.sort_by_key(|id| order.iter().position(|row| row == id).unwrap_or(usize::MAX));
    ids
}

fn request_rows(state: &AppState) -> Vec<String> {
    model::rows(state)
        .into_iter()
        .filter(|row| matches!(row.kind, RowKind::Request { .. }))
        .map(|row| row.id)
        .collect()
}

pub(super) fn modified_click(state: &mut AppState, id: &str) -> bool {
    let modifiers = state.keyboard_modifiers;
    if !(modifiers.command() || modifiers.shift()) {
        return false;
    }
    if !state
        .requests
        .values()
        .flatten()
        .any(|request| request.id == id)
    {
        return false;
    }
    if modifiers.shift()
        && let Some(anchor) = state.sidebar.selection_anchor.clone()
    {
        let rows = request_rows(state);
        let (from, to) = (
            rows.iter().position(|row| *row == anchor),
            rows.iter().position(|row| row == id),
        );
        if let (Some(from), Some(to)) = (from, to) {
            let (low, high) = (from.min(to), from.max(to));
            state.sidebar.selection = rows[low..=high].to_vec();
            return true;
        }
    }
    if let Some(position) = state
        .sidebar
        .selection
        .iter()
        .position(|picked| picked == id)
    {
        state.sidebar.selection.remove(position);
    } else {
        state.sidebar.selection.push(id.to_owned());
    }
    state.sidebar.selection_anchor = Some(id.to_owned());
    true
}

pub(super) fn dragged_ids(state: &AppState, dragged: &str) -> Vec<String> {
    if state.sidebar.selection.len() > 1 && state.sidebar.selection.iter().any(|id| id == dragged) {
        selected_ids(state)
    } else {
        vec![dragged.to_owned()]
    }
}

pub(super) fn drop_selection(state: &mut AppState, dragged: &str, target: &DropTarget) {
    let ids = dragged_ids(state, dragged);
    if ids.iter().any(|id| *id == target.id) {
        return;
    }
    tree::drop_items(state, dragged, &ids, target);
}

fn picked(state: &AppState) -> Vec<SavedRequest> {
    selected_ids(state)
        .iter()
        .filter_map(|id| {
            state
                .requests
                .values()
                .flatten()
                .find(|request| &request.id == id)
        })
        .cloned()
        .collect()
}

fn edit_selected(
    state: &mut AppState,
    what: &str,
    make: impl FnOnce(&[&SavedRequest]) -> Vec<Change>,
) {
    let requests = picked(state);
    let refs: Vec<&SavedRequest> = requests.iter().collect();
    let changes = make(&refs);
    if changes.is_empty() {
        state.status_message = Some(format!("No selected request needed a {what} change"));
        return;
    }
    let count = changes.len();
    let touched: HashSet<String> = changes
        .iter()
        .filter_map(|change| match change {
            Change::PutRequest(request) => Some(request.id.clone()),
            _ => None,
        })
        .collect();
    for change in &changes {
        if let Change::PutRequest(new) = change
            && let Some(slot) = state
                .requests
                .get_mut(&new.collection_id)
                .and_then(|list| list.iter_mut().find(|request| request.id == new.id))
        {
            *slot = (**new).clone();
        }
    }
    reload_clean_tabs(state, &touched);
    state.write(changes);
    state.status_message = Some(format!(
        "Changed the {what} of {count} request{}",
        if count == 1 { "" } else { "s" }
    ));
}

pub(super) fn reload_clean_tabs(state: &mut AppState, touched: &HashSet<String>) {
    for tab in &mut state.tabs.tabs {
        let Some((collection_id, request_id)) = &tab.saved_as else {
            continue;
        };
        if tab.modified || !touched.contains(request_id) {
            continue;
        }
        if let Some(saved) = state
            .requests
            .get(collection_id)
            .and_then(|list| list.iter().find(|request| &request.id == request_id))
        {
            tab.reload_saved(saved);
        }
    }
}

fn duplicate(state: &mut AppState) {
    let requests = picked(state);
    let refs: Vec<&SavedRequest> = requests.iter().collect();
    let mut copies = bulk::duplicates(&refs);
    let mut changes = Vec::new();
    for copy in &mut copies {
        let list = state
            .requests
            .entry(copy.collection_id.clone())
            .or_default();
        copy.sort_order = list
            .iter()
            .filter(|sibling| sibling.group_id == copy.group_id)
            .map(|sibling| sibling.sort_order)
            .max()
            .map_or(0, |last| last + 1);
        list.push(copy.clone());
        changes.push(Change::PutRequest(Box::new(copy.clone())));
    }
    let count = changes.len();
    state.write(changes);
    state.sidebar.selection = copies.into_iter().map(|copy| copy.id).collect();
    state.status_message = Some(format!(
        "Duplicated {count} request{}",
        if count == 1 { "" } else { "s" }
    ));
}

fn move_to(state: &mut AppState, parent_id: &str, parent_is_collection: bool) {
    let Some(collection_id) = (if parent_is_collection {
        Some(parent_id.to_owned())
    } else {
        workspace::root_collection_of(&state.groups, parent_id)
    }) else {
        return;
    };
    let ids = selected_ids(state);
    let plan = workspace::DropPlan {
        parent_id: parent_id.to_owned(),
        parent_is_collection,
        collection_id,
        anchor: workspace::DropAnchor::Append,
    };
    tree::move_items(state, &ids, plan);
}

#[cfg(test)]
mod tests {
    use iced::keyboard::Modifiers;

    use super::*;
    use crate::domain::collection::Collection;
    use crate::domain::group::Group;
    use crate::domain::request::AuthType;
    use crate::message::SidebarMsg;
    use crate::services::storage;
    use crate::test_support::TempDir;

    fn app() -> (AppState, TempDir, String) {
        let dir = TempDir::new("bulk");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let acme = Collection::new("Acme".into());
        storage::create_collection(&state.db(), &acme).unwrap();
        let folder = Group::new(acme.id.clone(), true, "Users".into(), 0);
        storage::create_group(&state.db(), &folder).unwrap();
        let mut requests = Vec::new();
        for (index, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
            let mut request = SavedRequest::new_in(acme.id.clone(), name.into());
            request.id = name.into();
            request.sort_order = i64::try_from(index).unwrap();
            request.auth_type = AuthType::Bearer;
            storage::create_request(&state.db(), &request).unwrap();
            requests.push(request);
        }
        state.sidebar.expanded.insert(acme.id.clone());
        let folder_id = folder.id.clone();
        state.groups.push(folder);
        state.requests.insert(acme.id.clone(), requests);
        state.collections.push(acme);
        (state, dir, folder_id)
    }

    fn send(state: &mut AppState, msg: SidebarMsg) {
        let _ = crate::app::update::update(state, Message::Sidebar(msg));
    }

    fn click(state: &mut AppState, id: &str, modifiers: Modifiers) {
        state.keyboard_modifiers = modifiers;
        send(state, SidebarMsg::ItemPressed(id.into()));
        send(state, SidebarMsg::ItemDragEnd);
        state.keyboard_modifiers = Modifiers::empty();
    }

    fn ctrl() -> Modifiers {
        Modifiers::CTRL | Modifiers::LOGO
    }

    fn ids(state: &AppState) -> Vec<&str> {
        state.sidebar.selection.iter().map(String::as_str).collect()
    }

    fn request<'a>(state: &'a AppState, id: &str) -> &'a SavedRequest {
        state
            .requests
            .values()
            .flatten()
            .find(|r| r.id == id)
            .unwrap()
    }

    fn select(state: &mut AppState, picked: &[&str]) {
        for id in picked {
            click(state, id, ctrl());
        }
    }

    #[test]
    fn ctrl_click_toggles_and_a_plain_click_clears() {
        let (mut state, _dir, _) = app();
        select(&mut state, &["a", "c"]);
        assert_eq!(ids(&state), ["a", "c"]);
        click(&mut state, "a", ctrl());
        assert_eq!(ids(&state), ["c"]);
        click(&mut state, "b", Modifiers::empty());
        assert!(state.sidebar.selection.is_empty());
    }

    #[test]
    fn shift_click_selects_the_rows_between() {
        let (mut state, _dir, _) = app();
        click(&mut state, "a", ctrl());
        click(&mut state, "c", Modifiers::SHIFT);
        assert_eq!(ids(&state), ["a", "b", "c"]);
    }

    #[test]
    fn bulk_delete_is_one_undo_that_restores_every_request() {
        let (mut state, _dir, _) = app();
        select(&mut state, &["a", "c"]);
        send(&mut state, SidebarMsg::Bulk(BulkMsg::Delete));
        let left: Vec<&str> = state
            .requests
            .values()
            .flatten()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(left, ["b", "d"]);
        assert!(state.sidebar.selection.is_empty());
        let stored = storage::get_requests(&state.db(), &state.collections[0].id).unwrap();
        assert_eq!(stored.len(), 2);
        send(&mut state, SidebarMsg::UndoDelete);
        let back: Vec<&str> = state
            .requests
            .values()
            .flatten()
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(back, ["a", "b", "c", "d"]);
        let stored = storage::get_requests(&state.db(), &state.collections[0].id).unwrap();
        assert_eq!(stored.len(), 4);
    }

    #[test]
    fn move_to_folder_moves_the_whole_selection_in_order() {
        let (mut state, _dir, folder) = app();
        select(&mut state, &["d", "b"]);
        send(
            &mut state,
            SidebarMsg::Bulk(BulkMsg::MoveTo {
                parent_id: folder.clone(),
                parent_is_collection: false,
            }),
        );
        assert_eq!(
            request(&state, "b").group_id.as_deref(),
            Some(folder.as_str())
        );
        assert_eq!(
            request(&state, "d").group_id.as_deref(),
            Some(folder.as_str())
        );
        assert!(request(&state, "b").sort_order < request(&state, "d").sort_order);
        assert!(request(&state, "a").group_id.is_none());
        let stored = storage::get_requests(&state.db(), &state.collections[0].id).unwrap();
        let in_folder = stored.iter().filter(|r| r.group_id.is_some()).count();
        assert_eq!(in_folder, 2);
    }

    #[test]
    fn dragging_a_selected_row_moves_every_selected_row() {
        let (mut state, _dir, folder) = app();
        select(&mut state, &["a", "b"]);
        send(&mut state, SidebarMsg::ItemPressed("a".into()));
        send(&mut state, SidebarMsg::ItemDragStarted("a".into()));
        send(
            &mut state,
            SidebarMsg::ItemDragHover {
                id: folder.clone(),
                position: crate::state::sidebar::DropPosition::Inside,
            },
        );
        send(&mut state, SidebarMsg::ItemDragEnd);
        assert_eq!(
            request(&state, "a").group_id.as_deref(),
            Some(folder.as_str())
        );
        assert_eq!(
            request(&state, "b").group_id.as_deref(),
            Some(folder.as_str())
        );
        assert!(request(&state, "c").group_id.is_none());
    }

    #[test]
    fn header_and_auth_edits_reach_memory_and_the_store() {
        let (mut state, _dir, _) = app();
        select(&mut state, &["a", "b"]);
        send(
            &mut state,
            SidebarMsg::Bulk(BulkMsg::HeaderNameChanged("X-Trace".into())),
        );
        send(
            &mut state,
            SidebarMsg::Bulk(BulkMsg::HeaderValueChanged("on".into())),
        );
        send(&mut state, SidebarMsg::Bulk(BulkMsg::SetHeader));
        send(&mut state, SidebarMsg::Bulk(BulkMsg::InheritAuth));
        for id in ["a", "b"] {
            assert_eq!(request(&state, id).headers[0].key, "X-Trace");
            assert_eq!(request(&state, id).auth_type, AuthType::Inherit);
        }
        assert_eq!(request(&state, "c").auth_type, AuthType::Bearer);
        let stored = storage::get_requests(&state.db(), &state.collections[0].id).unwrap();
        let a = stored.iter().find(|r| r.id == "a").unwrap();
        assert_eq!(a.headers[0].value, "on");
        assert_eq!(a.auth_type, AuthType::Inherit);
        send(&mut state, SidebarMsg::Bulk(BulkMsg::RemoveHeader));
        assert!(request(&state, "a").headers.is_empty());
    }

    #[test]
    fn duplicate_adds_copies_after_the_originals_in_their_folder() {
        let (mut state, _dir, _) = app();
        select(&mut state, &["a", "b"]);
        send(&mut state, SidebarMsg::Bulk(BulkMsg::Duplicate));
        let list = state.requests.values().next().unwrap();
        assert_eq!(list.len(), 6);
        assert!(list.iter().any(|r| r.name == "a copy"));
        let stored = storage::get_requests(&state.db(), &state.collections[0].id).unwrap();
        assert_eq!(stored.len(), 6);
    }

    #[test]
    fn run_selected_lists_only_the_selection() {
        let (mut state, _dir, _) = app();
        select(&mut state, &["b", "d"]);
        let ids = selected_ids(&state);
        let _ =
            crate::app::update::update(&mut state, Message::Runner(RunnerMsg::OpenedSelected(ids)));
        let runner = state.runner.as_ref().unwrap();
        let names: Vec<&str> = runner.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["b", "d"]);
    }
}
