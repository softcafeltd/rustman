//! The History panel lists summaries; an entry's request is read only when
//! it is opened, off the UI thread.

use iced::Task;
use rustman_core::history_mask::restore_credentials;
use rustman_core::store::StoreError;
use rustman_core::text::human_size;

use crate::app::AppState;
use crate::domain::collection::SavedRequest;
use crate::domain::group::inherited_auth;
use crate::domain::history::{HistoryEntry, OmittedContent, OmittedPart};
use crate::domain::model::Request;
use crate::message::{Message, SidebarMsg};
use crate::services::storage;
use crate::state::tabs::RequestTabState;

pub(super) fn open(state: &mut AppState, id: String) -> Task<Message> {
    let Some(store) = &state.store else {
        state.status_message =
            Some("History is unavailable: the database couldn't be opened".into());
        return Task::none();
    };
    let read = store.read(move |store| {
        storage::history_entry(store.connection(), &id).map_err(StoreError::new)
    });
    Task::perform(read, |result| {
        Message::Sidebar(SidebarMsg::HistoryRequestLoaded(result))
    })
}

pub(super) fn loaded(
    state: &mut AppState,
    result: Result<Option<HistoryEntry>, String>,
) -> Task<Message> {
    let save = state.sidebar.history_save_pending.take();
    match result {
        Ok(Some(mut entry)) => {
            let live = entry
                .source
                .as_deref()
                .and_then(|id| live_request(state, id));
            let missing = restore_credentials(&mut entry.request, live.as_ref());
            open_as_draft(state, &entry);
            let mut notes: Vec<String> = entry.omitted.iter().map(omitted_note).collect();
            if missing > 0 {
                notes.push("Credentials aren't kept in history: enter them again".to_owned());
            }
            if !notes.is_empty() {
                state.status_message = Some(notes.join(" · "));
            }
            if save.as_deref() == Some(entry.id.as_str()) {
                return crate::app::update::save_dialog::save(state);
            }
        }
        Ok(None) => state.status_message = Some("That history entry no longer exists".into()),
        Err(e) => state.status_message = Some(format!("Couldn't open the history entry: {e}")),
    }
    Task::none()
}

/// The saved request `id` as it is sent now, with the auth it inherits.
pub(in crate::app::update) fn live_request(state: &AppState, id: &str) -> Option<SavedRequest> {
    let saved = state.requests.values().flatten().find(|r| r.id == id)?;
    let collection = state
        .collections
        .iter()
        .find(|c| c.id == saved.collection_id)?;
    let parent = inherited_auth(collection, &state.groups, saved.group_id.as_deref());
    let mut request = Request::from(saved.clone());
    request.auth = request.auth.resolved_against(&parent);
    Some(SavedRequest::from(request))
}

/// Drops one entry from the list and the database.
pub(super) fn delete(state: &mut AppState, id: String) {
    state.history.retain(|entry| entry.id != id);
    state.sidebar.context_menu = None;
    if let Some(store) = &state.store {
        store.write_with(
            move |store| rustman_core::store::HistoryStore::delete_history_entry(store, &id),
            |e| Message::App(crate::message::AppMsg::StoreFailed(e)),
        );
    }
}

/// A history entry opens as a new unsaved tab holding the request as it was
/// sent, in no collection.
fn open_as_draft(state: &mut AppState, entry: &HistoryEntry) {
    let mut tab = RequestTabState::from_saved(&entry.request);
    tab.saved_as = None;
    state.tabs.tabs.push(tab);
    state.tabs.active = state.tabs.tabs.len() - 1;
    state.tabs.reveal_active();
}

fn omitted_note(part: &OmittedPart) -> String {
    let size = human_size(usize::try_from(part.bytes).unwrap_or(usize::MAX));
    match &part.what {
        OmittedContent::Body => format!("Body omitted from history ({size})"),
        OmittedContent::FormFile(key) => format!("File '{key}' omitted from history ({size})"),
    }
}

#[cfg(test)]
mod tests {
    use futures_util::StreamExt;
    use iced_runtime::Action;

    use super::*;
    use crate::test_support::TempDir;

    fn app() -> (AppState, TempDir) {
        let dir = TempDir::new("history-open");
        (crate::app::boot::load(dir.path().to_path_buf()), dir)
    }

    fn send(state: &mut AppState, msg: SidebarMsg) -> Task<Message> {
        crate::app::update::update(state, Message::Sidebar(msg))
    }

    /// The messages `task` ends with, as the runtime would deliver them.
    fn outputs(task: Task<Message>) -> Vec<Message> {
        let Some(stream) = iced_runtime::task::into_stream(task) else {
            return Vec::new();
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(
                stream
                    .filter_map(|action| async move {
                        match action {
                            Action::Output(message) => Some(message),
                            _ => None,
                        }
                    })
                    .collect(),
            )
    }

    fn recorded(state: &mut AppState, entry: &HistoryEntry) {
        storage::add_history(&state.db(), entry).unwrap();
        state.history.insert(0, entry.summary());
    }

    #[test]
    fn opening_an_entry_reads_it_in_the_background_then_opens_a_tab() {
        let (mut state, _dir) = app();
        let entry = rustman_testkit::history_entry();
        recorded(&mut state, &entry);
        let tabs = state.tabs.tabs.len();
        let task = send(&mut state, SidebarMsg::HistoryEntryOpened(entry.id.clone()));
        assert_eq!(
            state.tabs.tabs.len(),
            tabs,
            "nothing is read or built until the load finishes"
        );
        for message in outputs(task) {
            let _ = crate::app::update::update(&mut state, message);
        }
        assert_eq!(state.tabs.active_tab().url, entry.request.url);
        assert_eq!(state.status_message, None);
    }

    #[test]
    fn each_open_of_an_entry_is_its_own_unsaved_draft() {
        let (mut state, _dir) = app();
        let entry = rustman_testkit::history_entry();
        let tabs = state.tabs.tabs.len();
        for _ in 0..2 {
            let _ = send(
                &mut state,
                SidebarMsg::HistoryRequestLoaded(Ok(Some(entry.clone()))),
            );
        }
        assert_eq!(
            state.tabs.tabs.len(),
            tabs + 2,
            "the second open doesn't just focus the first"
        );
        assert!(
            state.tabs.tabs[tabs..]
                .iter()
                .all(|t| t.saved_as.is_none() && t.id != entry.request.id)
        );
        let _ = crate::app::update::update(
            &mut state,
            Message::Request(crate::message::RequestMsg::SaveRequest),
        );
        assert!(
            state.save_dialog.is_some(),
            "saving asks where, instead of writing under the sender's id"
        );
    }

    #[test]
    fn an_entry_cleared_before_it_is_opened_says_so() {
        let (mut state, _dir) = app();
        let entry = rustman_testkit::history_entry();
        recorded(&mut state, &entry);
        let _ = send(&mut state, SidebarMsg::ClearHistory);
        let task = send(&mut state, SidebarMsg::HistoryEntryOpened(entry.id.clone()));
        let tabs = state.tabs.tabs.len();
        for message in outputs(task) {
            let _ = crate::app::update::update(&mut state, message);
        }
        assert_eq!(state.tabs.tabs.len(), tabs);
        assert_eq!(
            state.status_message.as_deref(),
            Some("That history entry no longer exists")
        );
    }

    /// The store runs reads and writes in the order they were asked for, so
    /// an open asked for before a clear still finds its entry.
    #[test]
    fn an_open_asked_for_before_a_clear_still_finds_its_entry() {
        let (mut state, _dir) = app();
        let entry = rustman_testkit::history_entry();
        recorded(&mut state, &entry);
        let task = send(&mut state, SidebarMsg::HistoryEntryOpened(entry.id.clone()));
        let _ = send(&mut state, SidebarMsg::ClearHistory);
        let tabs = state.tabs.tabs.len();
        for message in outputs(task) {
            let _ = crate::app::update::update(&mut state, message);
        }
        assert_eq!(state.tabs.tabs.len(), tabs + 1);
        assert!(
            crate::services::storage::history_summaries(&state.db(), 10)
                .unwrap()
                .is_empty(),
            "and the clear landed"
        );
    }

    #[test]
    fn deleting_one_entry_keeps_the_rest_in_the_list_and_the_database() {
        let (mut state, _dir) = app();
        let kept = rustman_testkit::history_entry();
        let mut gone = kept.clone();
        gone.id = "hist-gone".into();
        gone.timestamp += 1;
        recorded(&mut state, &kept);
        recorded(&mut state, &gone);
        state.sidebar.context_menu = Some(gone.id.clone());
        let _ = send(&mut state, SidebarMsg::HistoryEntryDeleted(gone.id.clone()));
        assert_eq!(
            state
                .history
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            [kept.id.as_str()]
        );
        assert_eq!(state.sidebar.context_menu, None);
        let barrier = send(&mut state, SidebarMsg::HistoryEntryOpened(kept.id.clone()));
        for message in outputs(barrier) {
            let _ = crate::app::update::update(&mut state, message);
        }
        let stored = crate::services::storage::history_summaries(&state.db(), 10).unwrap();
        assert_eq!(
            stored.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            [kept.id.as_str()]
        );
    }

    #[test]
    fn save_to_collection_opens_the_entry_then_asks_where_to_save_it() {
        let (mut state, _dir) = app();
        let entry = rustman_testkit::history_entry();
        recorded(&mut state, &entry);
        let task = send(
            &mut state,
            SidebarMsg::HistoryEntrySaveAsked(entry.id.clone()),
        );
        for message in outputs(task) {
            let _ = crate::app::update::update(&mut state, message);
        }
        assert_eq!(state.tabs.active_tab().url, entry.request.url);
        assert!(state.save_dialog.is_some());
        assert_eq!(state.sidebar.history_save_pending, None);

        state.save_dialog = None;
        let _ = send(
            &mut state,
            SidebarMsg::HistoryRequestLoaded(Ok(Some(entry))),
        );
        assert!(
            state.save_dialog.is_none(),
            "a plain open after it does not ask again"
        );
    }

    #[test]
    fn the_panel_builds_filtered_with_a_menu_open_and_esc_clears_the_filter() {
        let (mut state, _dir) = app();
        let entry = rustman_testkit::history_entry();
        recorded(&mut state, &entry);
        state.sidebar.panel = crate::message::SidebarPanel::History;
        state.sidebar.context_menu = Some(entry.id.clone());
        for filter in ["", "no-such-thing"] {
            let _ = send(&mut state, SidebarMsg::HistoryFilterChanged(filter.into()));
            std::hint::black_box(crate::ui::layout::view(&state));
        }
        let _ = send(&mut state, SidebarMsg::CancelRename);
        assert!(state.sidebar.history_filter.is_empty());
    }

    #[test]
    fn parts_left_out_of_history_are_named_with_their_size() {
        let (mut state, _dir) = app();
        let mut entry = rustman_testkit::history_entry();
        entry.omitted = vec![
            OmittedPart {
                what: OmittedContent::Body,
                bytes: 14_200_000,
            },
            OmittedPart {
                what: OmittedContent::FormFile("avatar".into()),
                bytes: 2048,
            },
        ];
        let _ = send(
            &mut state,
            SidebarMsg::HistoryRequestLoaded(Ok(Some(entry))),
        );
        let size = |bytes| human_size(bytes);
        assert_eq!(
            state.status_message,
            Some(format!(
                "Body omitted from history ({}) · File 'avatar' omitted from history ({})",
                size(14_200_000),
                size(2048)
            ))
        );
    }
}
