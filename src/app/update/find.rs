use std::collections::HashSet;

use iced::Task;
use rustman_core::domain::collection::SavedRequest;
use rustman_core::search::{Haystack, find, replace};
use rustman_core::store::Change;

use crate::app::AppState;
use crate::message::{FindMsg, Message};
use crate::state::find::FindState;
use crate::ui::find::PATTERN_ID;

pub(super) fn handle(state: &mut AppState, msg: FindMsg) -> Task<Message> {
    match msg {
        FindMsg::Opened => {
            if state.find.is_none() {
                state.find = Some(FindState::default());
            }
            return iced::widget::operation::focus(PATTERN_ID);
        }
        FindMsg::Closed => state.find = None,
        FindMsg::PatternChanged(text) => edit(state, |find| find.query.pattern = text),
        FindMsg::ReplacementChanged(text) => {
            if let Some(find) = &mut state.find {
                find.replacement = text;
            }
        }
        FindMsg::RegexToggled => edit(state, |find| find.query.regex = !find.query.regex),
        FindMsg::CaseToggled => {
            edit(state, |find| {
                find.query.case_sensitive = !find.query.case_sensitive;
            });
        }
        FindMsg::WordToggled => edit(state, |find| find.query.whole_word = !find.query.whole_word),
        FindMsg::ScopeChosen(collection_id) => {
            edit(state, |find| find.query.collection_id = collection_id);
        }
        FindMsg::HitToggled(index) => {
            if let Some(checked) = state
                .find
                .as_mut()
                .and_then(|find| find.checked.get_mut(index))
            {
                *checked = !*checked;
            }
        }
        FindMsg::AllToggled(on) => {
            if let Some(find) = &mut state.find {
                find.checked.iter_mut().for_each(|checked| *checked = on);
            }
        }
        FindMsg::ReplaceSelected => replace_selected(state),
        FindMsg::UndoReplace => undo(state),
    }
    Task::none()
}

fn edit(state: &mut AppState, change: impl FnOnce(&mut FindState)) {
    let Some(find) = &mut state.find else {
        return;
    };
    change(find);
    find.message = None;
    search(state);
}

fn search(state: &mut AppState) {
    let Some(query) = state.find.as_ref().map(|find| find.query.clone()) else {
        return;
    };
    let result = if query.pattern.is_empty() {
        Ok(Vec::new())
    } else {
        let requests = ordered_requests(state);
        find(
            &Haystack::new(&state.collections, &state.groups, &requests),
            &query,
        )
    };
    let Some(find_state) = &mut state.find else {
        return;
    };
    match result {
        Ok(hits) => find_state.set_hits(hits),
        Err(error) => {
            find_state.set_hits(Vec::new());
            find_state.message = Some(error.to_string());
        }
    }
}

fn ordered_requests(state: &AppState) -> Vec<&SavedRequest> {
    state
        .collections
        .iter()
        .flat_map(|collection| state.requests.get(&collection.id).into_iter().flatten())
        .collect()
}

fn replace_selected(state: &mut AppState) {
    let Some(find_state) = &state.find else {
        return;
    };
    let selected = find_state.selected_slots();
    if selected.is_empty() {
        return;
    }
    let requests = ordered_requests(state);
    let result = replace(
        &Haystack::new(&state.collections, &state.groups, &requests),
        &find_state.query,
        &find_state.replacement,
        &selected,
    );
    let changes = match result {
        Ok(changes) => changes,
        Err(error) => {
            set_message(state, error.to_string());
            return;
        }
    };
    if changes.is_empty() {
        set_message(state, "Nothing to replace".to_owned());
        return;
    }
    let inverse = inverse_of(state, &changes);
    let count = changes.len();
    commit(state, changes);
    if let Some(find_state) = &mut state.find {
        find_state.undo = Some(inverse);
    }
    search(state);
    set_message(state, format!("Replaced in {count} item{}", plural(count)));
}

fn undo(state: &mut AppState) {
    let Some(inverse) = state.find.as_mut().and_then(|find| find.undo.take()) else {
        return;
    };
    let count = inverse.len();
    commit(state, inverse);
    search(state);
    set_message(state, format!("Restored {count} item{}", plural(count)));
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn set_message(state: &mut AppState, message: String) {
    if let Some(find) = &mut state.find {
        find.message = Some(message);
    }
}

fn inverse_of(state: &AppState, changes: &[Change]) -> Vec<Change> {
    changes
        .iter()
        .filter_map(|change| match change {
            Change::PutRequest(new) => state
                .requests
                .get(&new.collection_id)?
                .iter()
                .find(|request| request.id == new.id)
                .map(|old| Change::PutRequest(Box::new(old.clone()))),
            Change::RenameCollection { id, .. } => state
                .collections
                .iter()
                .find(|collection| &collection.id == id)
                .map(|old| Change::RenameCollection {
                    id: id.clone(),
                    name: old.name.clone(),
                }),
            Change::RenameGroup { id, .. } => state
                .groups
                .iter()
                .find(|group| &group.id == id)
                .map(|old| Change::RenameGroup {
                    id: id.clone(),
                    name: old.name.clone(),
                }),
            _ => None,
        })
        .collect()
}

fn commit(state: &mut AppState, changes: Vec<Change>) {
    let mut touched = HashSet::new();
    for change in &changes {
        match change {
            Change::PutRequest(new) => {
                if let Some(slot) = state
                    .requests
                    .get_mut(&new.collection_id)
                    .and_then(|list| list.iter_mut().find(|request| request.id == new.id))
                {
                    *slot = (**new).clone();
                    touched.insert(new.id.clone());
                }
            }
            Change::RenameCollection { id, name } => {
                if let Some(collection) = state.collections.iter_mut().find(|c| &c.id == id) {
                    collection.name.clone_from(name);
                }
            }
            Change::RenameGroup { id, name } => {
                if let Some(group) = state.groups.iter_mut().find(|g| &g.id == id) {
                    group.name.clone_from(name);
                }
            }
            _ => {}
        }
    }
    reload_clean_tabs(state, &touched);
    state.write(changes);
}

fn reload_clean_tabs(state: &mut AppState, touched: &HashSet<String>) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::collection::Collection;
    use crate::services::storage;
    use crate::test_support::TempDir;

    const OLD: &str = "https://staging.example.com/orders";

    fn app() -> (AppState, TempDir) {
        let dir = TempDir::new("find");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let collection = Collection::new("Shop".into());
        storage::create_collection(&state.db(), &collection).unwrap();
        let mut request = SavedRequest::new_in(collection.id.clone(), "Orders".into());
        request.url = OLD.into();
        storage::create_request(&state.db(), &request).unwrap();
        state.requests.insert(collection.id.clone(), vec![request]);
        state.collections.push(collection);
        (state, dir)
    }

    fn url(state: &AppState) -> String {
        state
            .requests
            .values()
            .flatten()
            .next()
            .unwrap()
            .url
            .clone()
    }

    fn stored_url(state: &AppState) -> String {
        let id = &state.collections[0].id;
        storage::get_requests(&state.db(), id).unwrap()[0]
            .url
            .clone()
    }

    fn type_query(state: &mut AppState) {
        let _ = handle(state, FindMsg::Opened);
        let _ = handle(state, FindMsg::PatternChanged("staging.example.com".into()));
        let _ = handle(state, FindMsg::ReplacementChanged("api.example.com".into()));
    }

    #[test]
    fn replace_writes_memory_and_store_and_undo_restores_both() {
        let (mut state, _dir) = app();
        type_query(&mut state);
        assert_eq!(state.find.as_ref().unwrap().hits.len(), 1);
        let _ = handle(&mut state, FindMsg::ReplaceSelected);
        assert_eq!(url(&state), "https://api.example.com/orders");
        assert_eq!(stored_url(&state), "https://api.example.com/orders");
        let _ = handle(&mut state, FindMsg::UndoReplace);
        assert_eq!(url(&state), OLD);
        assert_eq!(stored_url(&state), OLD);
    }

    #[test]
    fn unchecked_hits_are_left_alone() {
        let (mut state, _dir) = app();
        type_query(&mut state);
        let _ = handle(&mut state, FindMsg::AllToggled(false));
        let _ = handle(&mut state, FindMsg::ReplaceSelected);
        assert_eq!(url(&state), OLD);
        assert_eq!(stored_url(&state), OLD);
    }

    #[test]
    fn a_bad_pattern_shows_a_message_and_no_hits() {
        let (mut state, _dir) = app();
        let _ = handle(&mut state, FindMsg::Opened);
        let _ = handle(&mut state, FindMsg::RegexToggled);
        let _ = handle(&mut state, FindMsg::PatternChanged("(".into()));
        let find = state.find.as_ref().unwrap();
        assert!(find.hits.is_empty());
        assert!(
            find.message
                .as_deref()
                .is_some_and(|m| m.starts_with("Invalid pattern"))
        );
    }
}
