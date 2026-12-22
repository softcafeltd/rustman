//! The History list saved as a HAR file.

use iced::Task;
use rustman_core::history_mask::restore_credentials;
use rustman_core::store::HistoryStore as _;
use rustman_formats::har;

use super::{save_text, save_without_secrets};
use crate::app::AppState;
use crate::app::update::sidebar::history::live_request;
use crate::domain::environment::{AppEnvironment, layered_with_globals};
use crate::domain::history::HistoryEntry;
use crate::message::{ImportMsg, Message};
use crate::services::import::ExportOptions;

const FILE_NAME: &str = "rustman-history.har";
const TITLE: &str = "Export History";

/// Closes the dialog and reads the listed entries.
pub(super) fn read(state: &mut AppState) -> Task<Message> {
    let Some(export) = state.history_export.take() else {
        return Task::none();
    };
    let Some(store) = &state.store else {
        state.status_message =
            Some("History is unavailable: the database couldn't be opened".to_owned());
        return Task::none();
    };
    let count = state.history.len();
    let reading = store.read(move |store| store.recent_history(count));
    Task::perform(reading, move |entries| {
        Message::Import(ImportMsg::HistoryExportRead {
            entries,
            include_secrets: export.include_secrets,
        })
    })
}

pub(super) fn save(
    state: &mut AppState,
    entries: Result<Vec<HistoryEntry>, String>,
    include_secrets: bool,
) -> Task<Message> {
    let entries = match entries {
        Ok(entries) => entries,
        Err(e) => {
            state.status_message = Some(format!("Couldn't read the history: {e}"));
            return Task::none();
        }
    };
    let text = exported(state, entries, ExportOptions { include_secrets });
    if include_secrets {
        return save_text(FILE_NAME.to_owned(), TITLE, text);
    }
    save_without_secrets(state, &[], FILE_NAME.to_owned(), TITLE, text)
}

/// The entries oldest first, as a browser writes them. Credentials history
/// doesn't keep come from the saved request an entry was sent from.
fn exported(state: &AppState, mut entries: Vec<HistoryEntry>, options: ExportOptions) -> String {
    entries.sort_by_key(|entry| entry.timestamp);
    let calls: Vec<_> = entries
        .iter_mut()
        .map(|entry| {
            let live = entry
                .source
                .as_deref()
                .and_then(|id| live_request(state, id));
            restore_credentials(&mut entry.request, live.as_ref());
            let env = env_of(state, live.as_ref().map(|request| &*request.collection_id));
            har::from_history(entry, env.as_ref())
        })
        .collect();
    har::export(&calls, options)
}

fn env_of(state: &AppState, collection_id: Option<&str>) -> Option<AppEnvironment> {
    let variables = state
        .collections
        .iter()
        .find(|collection| Some(collection.id.as_str()) == collection_id)
        .map_or(&[][..], |collection| collection.variables.as_slice());
    layered_with_globals(&state.globals, variables, state.active_env())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::collection::SavedRequest;
    use crate::domain::request::AuthType;
    use crate::test_support::TempDir;

    fn send(state: &mut AppState, msg: ImportMsg) {
        let _ = crate::app::update::update(state, Message::Import(msg));
    }

    fn state_and_entry(dir: &TempDir) -> (AppState, HistoryEntry) {
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let collection = crate::domain::collection::Collection::new("API".into());
        let mut saved = SavedRequest::new_in(collection.id.clone(), "r".into());
        saved.url = "https://a.test/items".into();
        saved.auth_type = AuthType::Bearer;
        saved.bearer_token = "live-token".into();
        let mut sent = saved.clone();
        rustman_core::history_mask::mask_credentials(&mut sent);
        let mut entry = HistoryEntry::new(sent, 200, 5);
        entry.source = Some(saved.id.clone());
        state.requests.insert(collection.id.clone(), vec![saved]);
        state.collections.push(collection);
        (state, entry)
    }

    #[test]
    fn credentials_are_in_the_file_only_when_asked_for() {
        let dir = TempDir::new("history-har");
        let (state, entry) = state_and_entry(&dir);
        let text = |include_secrets| {
            exported(
                &state,
                vec![entry.clone()],
                ExportOptions { include_secrets },
            )
        };
        assert!(!text(false).contains("live-token"));
        assert!(text(false).contains("https://a.test/items"));
        assert!(text(true).contains("Bearer live-token"));
    }

    #[test]
    fn a_secret_typed_into_a_url_holds_the_export_back() {
        let dir = TempDir::new("history-har-held");
        let (mut state, mut entry) = state_and_entry(&dir);
        state.globals.push(crate::domain::variable::Variable {
            key: "pin".into(),
            value: "typed-secret".into(),
            kind: crate::domain::variable::VariableKind::Secret,
            ..crate::domain::variable::Variable::new_empty()
        });
        entry.request.url = "https://a.test/typed-secret".into();
        send(&mut state, ImportMsg::HistoryExportOpened);
        assert!(state.modal_open());
        send(
            &mut state,
            ImportMsg::HistoryExportRead {
                entries: Ok(vec![entry]),
                include_secrets: false,
            },
        );
        let held = state.pending_export.as_ref().expect("the export is held");
        assert_eq!(held.names, ["pin"]);
        assert!(held.file_name.ends_with(".har"));
    }

    #[test]
    fn the_secrets_switch_starts_off_every_time() {
        let dir = TempDir::new("history-har-switch");
        let (mut state, _) = state_and_entry(&dir);
        send(&mut state, ImportMsg::HistoryExportOpened);
        send(&mut state, ImportMsg::HistoryExportSecretsToggled);
        assert!(state.history_export.unwrap().include_secrets);
        send(&mut state, ImportMsg::HistoryExportClosed);
        send(&mut state, ImportMsg::HistoryExportOpened);
        assert!(!state.history_export.unwrap().include_secrets);
    }
}
