mod captures;
mod clash;
mod history;

#[cfg(test)]
pub(in crate::app::update) use captures::write as write_captures;

use std::fmt::Write as _;

use iced::Task;

use crate::app::AppState;
use crate::message::{AppMsg, ImportMsg, Message};
use crate::services::import::{ImportOutcome, ImportedSpec};
use crate::state::export::HarExport;

pub(super) fn handle(state: &mut AppState, msg: ImportMsg) -> Task<Message> {
    match msg {
        ImportMsg::ImportCollectionFile => {
            state.import_dialog_open = false;
            pick_collection_file(state.har_options, state.keeps_imported_spec)
        }

        ImportMsg::OpenExportDialog(col_id) => {
            state.export_dialog_collection = Some(col_id);
            state.sidebar.export_include_secrets = false;
            state.sidebar.context_menu = None;
            Task::none()
        }

        ImportMsg::ExportIncludeSecretsToggled => {
            state.sidebar.export_include_secrets = !state.sidebar.export_include_secrets;
            Task::none()
        }

        ImportMsg::CloseExportDialog => {
            state.export_dialog_collection = None;
            Task::none()
        }

        ImportMsg::ExportCollectionJson(col_id) => {
            export_collection(state, &col_id, Format::Rustman)
        }
        ImportMsg::ExportCollection(col_id) => export_collection(state, &col_id, Format::Postman),

        ImportMsg::ExportAllCollections => {
            let all: Vec<crate::domain::group::ImportedCollection> = state
                .collections
                .iter()
                .map(|c| crate::app::tree::collection_from_state(state, c))
                .collect();
            if all.is_empty() {
                state.status_message = Some("Nothing to export — no collections yet".to_owned());
                return Task::none();
            }
            let json = crate::services::import::native_export_all(
                &all,
                crate::services::import::ExportOptions::default(),
            );
            let file_name = "rustman-collections.json".to_owned();
            save_without_secrets(state, &all, file_name, "Export All Collections", json)
        }

        ImportMsg::AttachSpec(collection_id) => {
            state.sidebar.context_menu = None;
            pick_spec_file(collection_id)
        }

        ImportMsg::SpecPicked {
            collection_id,
            name,
            source,
        } => {
            state.status_message = Some(
                match state.attach_spec(&collection_id, name.clone(), source) {
                    Ok(_) => format!("Responses of this collection are now checked against {name}"),
                    Err(e) => format!("Couldn't use {name} as an API spec: {e}"),
                },
            );
            Task::none()
        }

        ImportMsg::DetachSpec(collection_id) => {
            state.sidebar.context_menu = None;
            if state.detach_spec(&collection_id) {
                state.status_message = Some(
                    "API spec detached: responses are no longer checked against it".to_owned(),
                );
            }
            Task::none()
        }

        ImportMsg::CollectionsImported(outcome) => {
            clash::add(state, outcome, 0);
            Task::none()
        }

        ImportMsg::EnvironmentImported(imported) => {
            import_environment(state, imported);
            Task::none()
        }

        ImportMsg::GlobalsImported(imported) => {
            import_globals(state, imported);
            Task::none()
        }

        ImportMsg::ExportEnvironment(id, include_secrets) => {
            state.sidebar.context_menu = None;
            let Some(environment) = state.environments.iter().find(|e| e.id == id) else {
                return Task::none();
            };
            let json =
                crate::services::import::postman_environment::export(environment, include_secrets);
            let file_name = format!("{}.postman_environment.json", environment.name);
            let title = "Export Postman Environment";
            if include_secrets {
                return save_text(file_name, title, json);
            }
            save_without_secrets(state, &[], file_name, title, json)
        }

        ImportMsg::HarRepeatsToggled => {
            state.har_options.skip_repeats = !state.har_options.skip_repeats;
            Task::none()
        }

        ImportMsg::HarStaticFilesToggled => {
            state.har_options.skip_static = !state.har_options.skip_static;
            Task::none()
        }

        ImportMsg::KeepSpecToggled => {
            state.keeps_imported_spec = !state.keeps_imported_spec;
            Task::none()
        }

        ImportMsg::HarExportOpened => {
            state.har_export = Some(HarExport::default());
            Task::none()
        }

        ImportMsg::HarExportSecretsToggled => {
            if let Some(export) = &mut state.har_export {
                export.include_secrets = !export.include_secrets;
            }
            Task::none()
        }

        ImportMsg::HarExportClosed => {
            state.har_export = None;
            Task::none()
        }

        ImportMsg::HarExportConfirmed => match state.har_export.take() {
            Some(HarExport {
                include_secrets,
                captures: Some(captures),
            }) => captures::write(captures, include_secrets),
            Some(export) => history::read(state, export.include_secrets),
            None => Task::none(),
        },

        ImportMsg::CapturesExported {
            text,
            include_secrets,
        } => captures::save(state, text, include_secrets),

        ImportMsg::HistoryExportRead {
            entries,
            include_secrets,
        } => history::save(state, entries, include_secrets),

        ImportMsg::HeldExportConfirmed => match state.pending_export.take() {
            Some(held) => save_text(held.file_name, held.title, held.json),
            None => Task::none(),
        },

        ImportMsg::HeldExportCancelled => {
            state.pending_export = None;
            Task::none()
        }

        ImportMsg::ClashResolved(choice) => {
            clash::resolve(state, choice);
            Task::none()
        }

        ImportMsg::ExportDone(path) => {
            state.status_message = Some(format!("Exported to {path}"));
            Task::none()
        }

        ImportMsg::ExportFailed(e) => {
            state.status_message = Some(format!("Export failed: {e}"));
            Task::none()
        }

        ImportMsg::Error(e) => {
            state.status_message = Some(format!("Import error: {e}"));
            Task::none()
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Format {
    Postman,
    Rustman,
}

/// What a Postman file can't hold of a collection with `flows` flows and
/// `sockets` requests made for another protocol than HTTP.
fn lost_in_postman(flows: usize, sockets: usize) -> Option<String> {
    let flows = match flows {
        0 => None,
        1 => Some("1 flow isn't in the Postman file".to_owned()),
        n => Some(format!("{n} flows aren't in the Postman file")),
    };
    let sockets = match sockets {
        0 => None,
        1 => Some("1 request that isn't HTTP is a plain GET in the Postman file".to_owned()),
        n => Some(format!(
            "{n} requests that aren't HTTP are plain GETs in the Postman file"
        )),
    };
    let lost: Vec<String> = flows.into_iter().chain(sockets).collect();
    (!lost.is_empty()).then(|| {
        format!(
            "{}. Export as Rustman JSON to keep everything.",
            lost.join("; ")
        )
    })
}

/// Closes the Export dialog and saves the collection in `format`, with
/// secrets only when the dialog's switch was on.
fn export_collection(state: &mut AppState, col_id: &str, format: Format) -> Task<Message> {
    state.export_dialog_collection = None;
    let Some((collection, json)) = exported(state, col_id, format) else {
        return Task::none();
    };
    if matches!(format, Format::Postman)
        && let Some(lost) = lost_in_postman(
            collection.flows.len(),
            state.requests.get(col_id).map_or(0, |requests| {
                requests.iter().filter(|r| !r.protocol.is_http()).count()
            }),
        )
    {
        state.status_message = Some(lost);
    }
    let name = &collection.collection.name;
    let (file_name, title) = match format {
        Format::Postman => (
            format!("{name}.postman_collection.json"),
            "Export Postman Collection",
        ),
        Format::Rustman => (format!("{name}.rustman.json"), "Export Rustman Collection"),
    };
    if state.sidebar.export_include_secrets {
        return save_text(file_name, title, json);
    }
    save_without_secrets(state, &[collection], file_name, title, json)
}

/// Saves an export meant to hold no secrets. One that still has the value of
/// a secret variable or of a credential in `exported`, say typed into a body
/// or a param, waits for the user to confirm it.
fn save_without_secrets(
    state: &mut AppState,
    exported: &[crate::domain::group::ImportedCollection],
    file_name: String,
    title: &'static str,
    json: String,
) -> Task<Message> {
    let mut secrets = rustman_core::leaks::KnownSecrets::default();
    for environment in &state.environments {
        secrets.add_environment(environment);
    }
    secrets.add_variables(&state.globals);
    for collection in &state.collections {
        secrets.add_variables(&collection.variables);
    }
    for collection in exported {
        secrets.add_collection(collection);
    }
    let names = secrets.names_in(&json);
    if names.is_empty() {
        return save_text(file_name, title, json);
    }
    state.pending_export = Some(crate::state::export::PendingExport {
        file_name,
        title,
        json,
        names,
    });
    Task::none()
}

/// Adds an imported environment, active only when it is the first.
fn import_environment(
    state: &mut AppState,
    imported: crate::services::import::postman_environment::ImportedEnvironment,
) {
    let mut environment = imported.environment;
    environment.is_active = state.environments.is_empty();
    state.write(vec![rustman_core::store::Change::PutEnvironment(
        environment.clone(),
    )]);
    let mut summary = format!(
        "Imported environment \"{}\" with {} variable{}",
        environment.name,
        environment.variables.len(),
        if environment.variables.len() == 1 {
            ""
        } else {
            "s"
        }
    );
    for warning in &imported.warnings {
        let _ = write!(summary, " · {warning}");
    }
    state.environments.push(environment);
    state.status_message = Some(summary);
}

/// Merges imported globals into the workspace's: a name already there takes
/// the imported row, new names are added at the end.
fn import_globals(
    state: &mut AppState,
    imported: crate::services::import::postman_environment::ImportedGlobals,
) {
    let count = imported.variables.len();
    for variable in imported.variables {
        match state.globals.iter_mut().find(|g| g.key == variable.key) {
            Some(existing) => *existing = variable,
            None => state.globals.push(variable),
        }
    }
    state.write(vec![rustman_core::store::Change::PutGlobals(
        state.globals.clone(),
    )]);
    let mut summary = format!(
        "Imported {count} global variable{}",
        if count == 1 { "" } else { "s" }
    );
    for warning in &imported.warnings {
        let _ = write!(summary, " · {warning}");
    }
    state.status_message = Some(summary);
}

pub(in crate::app::update) fn export_requests(
    state: &mut AppState,
    ids: &[String],
) -> Task<Message> {
    let collection = crate::domain::collection::Collection::new("Selected requests".to_owned());
    let requests: Vec<crate::domain::collection::SavedRequest> = ids
        .iter()
        .filter_map(|id| {
            state
                .requests
                .values()
                .flatten()
                .find(|request| &request.id == id)
        })
        .enumerate()
        .map(|(order, request)| {
            let mut copy = request.clone();
            copy.collection_id.clone_from(&collection.id);
            copy.group_id = None;
            copy.sort_order = i64::try_from(order).unwrap_or(i64::MAX);
            copy
        })
        .collect();
    if requests.is_empty() {
        return Task::none();
    }
    let imported = crate::domain::group::ImportedCollection {
        collection,
        requests,
        groups: Vec::new(),
        flows: Vec::new(),
    };
    let json = crate::services::import::native_export(
        &imported,
        crate::services::import::ExportOptions::default(),
    );
    save_without_secrets(
        state,
        &[imported],
        "selected-requests.rustman.json".to_owned(),
        "Export Selected Requests",
        json,
    )
}

/// What a picked file turned out to be.
enum Picked {
    Collections(crate::services::import::ImportOutcome),
    Environment(crate::services::import::postman_environment::ImportedEnvironment),
    Globals(crate::services::import::postman_environment::ImportedGlobals),
}

fn read_picked(text: &str, har: rustman_formats::har::HarOptions) -> Result<Picked, String> {
    use crate::services::import::postman_environment as environment;
    if environment::looks_like_globals(text) {
        return environment::import_globals(text).map(Picked::Globals);
    }
    if environment::looks_like_environment(text) {
        return environment::import(text).map(Picked::Environment);
    }
    crate::services::import::FormatRegistry::with_har_options(har)
        .import(text)
        .map(Picked::Collections)
}

/// `outcome` with `source` as the spec of its collection, if it is one.
fn with_spec(outcome: ImportOutcome, name: String, source: String) -> ImportOutcome {
    let is_spec = rustman_formats::import::swagger::read_spec(&source).is_ok();
    ImportOutcome {
        spec: is_spec.then_some(ImportedSpec { name, source }),
        ..outcome
    }
}

/// The collection and its export as JSON.
fn exported(
    state: &AppState,
    col_id: &str,
    format: Format,
) -> Option<(crate::domain::group::ImportedCollection, String)> {
    let collection = state.collections.iter().find(|c| c.id == col_id)?;
    let imported = crate::app::tree::collection_from_state(state, collection);
    let options = crate::services::import::ExportOptions {
        include_secrets: state.sidebar.export_include_secrets,
    };
    let json = match format {
        Format::Postman => crate::services::import::postman::export(&imported, options),
        Format::Rustman => crate::services::import::native_export(&imported, options),
    };
    Some((imported, json))
}

fn pick_spec_file(collection_id: String) -> Task<Message> {
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .add_filter("OpenAPI or Swagger", &["json", "yml", "yaml"])
                .set_title("Attach an OpenAPI or Swagger file to check responses against")
                .pick_file()
                .await?;
            let limit = crate::consts::IMPORT_FILE_LIMIT;
            let name = file.file_name();
            Some(
                match crate::services::files::read_capped(file.path(), limit).await {
                    Ok(bytes) => Ok((
                        collection_id,
                        name,
                        String::from_utf8_lossy(&bytes).into_owned(),
                    )),
                    Err(e) => Err(e.describe(&name, limit)),
                },
            )
        },
        |outcome| match outcome {
            Some(Ok((collection_id, name, source))) => Message::Import(ImportMsg::SpecPicked {
                collection_id,
                name,
                source,
            }),
            Some(Err(e)) => Message::Import(ImportMsg::Error(e)),
            None => Message::App(AppMsg::Noop),
        },
    )
}

fn pick_collection_file(har: rustman_formats::har::HarOptions, keeps_spec: bool) -> Task<Message> {
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .add_filter("JSON | YAML | HAR", &["json", "yml", "yaml", "har"])
                .set_title(
                    "Import a collection or environment (Postman, OpenAPI, HTTPie, HAR or Rustman)",
                )
                .pick_file()
                .await?;
            let limit = crate::consts::IMPORT_FILE_LIMIT;
            Some(
                match crate::services::files::read_capped(file.path(), limit).await {
                    Ok(bytes) => {
                        let text = String::from_utf8_lossy(&bytes).into_owned();
                        read_picked(&text, har).map(|picked| match picked {
                            Picked::Collections(outcome) if keeps_spec => {
                                Picked::Collections(with_spec(outcome, file.file_name(), text))
                            }
                            picked => picked,
                        })
                    }
                    Err(e) => Err(e.describe(&file.file_name(), limit)),
                },
            )
        },
        |outcome| match outcome {
            Some(Ok(Picked::Collections(outcome))) => {
                Message::Import(ImportMsg::CollectionsImported(outcome))
            }
            Some(Ok(Picked::Environment(imported))) => {
                Message::Import(ImportMsg::EnvironmentImported(imported))
            }
            Some(Ok(Picked::Globals(imported))) => {
                Message::Import(ImportMsg::GlobalsImported(imported))
            }
            Some(Err(e)) => Message::Import(ImportMsg::Error(e)),
            None => Message::App(AppMsg::Noop),
        },
    )
}

/// Warnings listed in the import summary; the rest are counted.
const WARNINGS_LISTED: usize = 3;

/// "Imported 12 requests · 2 warnings: …", naming what didn't carry over.
fn import_summary(requests: usize, warnings: &[String]) -> String {
    let mut summary = format!(
        "Imported {requests} request{}",
        if requests == 1 { "" } else { "s" }
    );
    if warnings.is_empty() {
        return summary;
    }
    let s = if warnings.len() == 1 { "" } else { "s" };
    let _ = write!(summary, " · {} warning{s}: ", warnings.len());
    summary.push_str(
        &warnings
            .iter()
            .take(WARNINGS_LISTED)
            .cloned()
            .collect::<Vec<_>>()
            .join("; "),
    );
    if warnings.len() > WARNINGS_LISTED {
        let _ = write!(summary, "; and {} more", warnings.len() - WARNINGS_LISTED);
    }
    summary
}

/// Ask where to save `text`, write it, and report the outcome. Cancelling
/// the dialog is silent; a failed write is reported, never shown as success.
pub(in crate::app::update) fn save_text(
    file_name: String,
    title: &'static str,
    text: String,
) -> Task<Message> {
    let kind = std::path::Path::new(&file_name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("json")
        .to_owned();
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .set_file_name(&file_name)
                .add_filter(kind.to_ascii_uppercase(), &[&kind])
                .set_title(title)
                .save_file()
                .await?;
            let path = file.path().to_path_buf();
            let written = tokio::task::spawn_blocking({
                let path = path.clone();
                move || write_atomically(&path, text.as_bytes())
            })
            .await
            .map_err(std::io::Error::other)
            .and_then(|r| r);
            Some(
                written
                    .map(|()| path.display().to_string())
                    .map_err(|e| format!("{}: {e}", path.display())),
            )
        },
        |outcome| match outcome {
            Some(Ok(path)) => Message::Import(ImportMsg::ExportDone(path)),
            Some(Err(e)) => Message::Import(ImportMsg::ExportFailed(e)),
            None => Message::App(AppMsg::Noop),
        },
    )
}

/// Writes beside `path`, then renames over it, so a failed write never
/// destroys the file being replaced.
fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        // Best effort: the write error is the one worth reporting.
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{import_summary, write_atomically};
    use crate::services::import::ImportOutcome;
    use crate::test_support::TempDir;

    #[test]
    fn a_postman_export_says_what_it_loses() {
        use super::lost_in_postman;
        assert_eq!(lost_in_postman(0, 0), None);
        let both = lost_in_postman(2, 1).unwrap();
        assert!(
            both.starts_with("2 flows aren't in the Postman file; 1 request"),
            "{both}"
        );
        assert!(lost_in_postman(0, 3).unwrap().starts_with("3 requests"));
    }

    #[test]
    fn the_import_summary_names_what_did_not_carry_over() {
        let clean: ImportOutcome = vec![crate::test_support::sample_collection()].into();
        let requests = clean.collections[0].all_requests().len();
        assert_eq!(
            import_summary(requests, &[]),
            format!("Imported {requests} requests")
        );
        let warnings = [
            "PROPFIND imported as GET".to_owned(),
            "Digest auth isn't supported".to_owned(),
        ];
        assert_eq!(
            import_summary(requests, &warnings),
            format!(
                "Imported {requests} requests · 2 warnings: PROPFIND imported as GET; Digest auth isn't supported"
            )
        );
        let many: Vec<String> = (1..=5).map(|i| format!("w{i}")).collect();
        assert!(import_summary(requests, &many).ends_with("w1; w2; w3; and 2 more"));
    }

    #[test]
    fn secrets_leave_with_an_export_only_when_the_switch_is_on() {
        let dir = TempDir::new("export-secrets");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut collection = crate::test_support::sample_collection();
        collection.requests[0].auth_type = crate::domain::request::AuthType::Bearer;
        collection.requests[0].bearer_token = "s3cret-token".into();
        let id = collection.collection.id.clone();
        crate::app::tree::insert_collection(&mut state, collection);
        let send = |state: &mut crate::app::AppState, msg| {
            let _ = crate::app::update::update(state, crate::message::Message::Import(msg));
        };
        send(&mut state, super::ImportMsg::OpenExportDialog(id.clone()));
        for format in [super::Format::Postman, super::Format::Rustman] {
            assert!(
                !super::exported(&state, &id, format)
                    .unwrap()
                    .1
                    .contains("s3cret-token"),
                "{format:?} strips by default"
            );
        }
        send(&mut state, super::ImportMsg::ExportIncludeSecretsToggled);
        for format in [super::Format::Postman, super::Format::Rustman] {
            assert!(
                super::exported(&state, &id, format)
                    .unwrap()
                    .1
                    .contains("s3cret-token"),
                "{format:?} keeps them when asked"
            );
        }
        send(&mut state, super::ImportMsg::OpenExportDialog(id));
        assert!(
            !state.sidebar.export_include_secrets,
            "every export starts with secrets left out"
        );
    }

    #[test]
    fn a_picked_globals_file_merges_into_the_globals_and_is_saved() {
        let dir = TempDir::new("globals-import");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut existing = crate::domain::variable::Variable::new_empty();
        existing.key = "tenant".into();
        existing.value = "old".into();
        state.globals = vec![existing];
        let file = r#"{"_postman_variable_scope": "globals", "values": [
            {"key": "tenant", "value": "acme", "enabled": true},
            {"key": "region", "value": "eu", "enabled": true}
        ]}"#;
        let super::Picked::Globals(imported) =
            super::read_picked(file, Default::default()).expect("reads")
        else {
            panic!("a globals file is neither a collection nor an environment")
        };
        let _ = crate::app::update::update(
            &mut state,
            crate::message::Message::Import(super::ImportMsg::GlobalsImported(imported)),
        );

        let rows: Vec<(&str, &str)> = state
            .globals
            .iter()
            .map(|g| (g.key.as_str(), g.value.as_str()))
            .collect();
        assert_eq!(rows, [("tenant", "acme"), ("region", "eu")]);
        assert!(state.environments.is_empty());
        assert_eq!(
            state.status_message.as_deref(),
            Some("Imported 2 global variables")
        );

        drop(state);
        let reloaded = crate::app::boot::load(dir.path().to_path_buf());
        assert_eq!(reloaded.globals.len(), 2, "the globals were saved");
    }

    #[test]
    fn a_picked_environment_file_is_added_and_the_first_one_is_active() {
        let dir = TempDir::new("env-import");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let file = r#"{"name": "Staging", "values": [{"key": "base_url", "value": "https://s.test", "enabled": true}]}"#;
        for _ in 0..2 {
            let picked = super::read_picked(file, Default::default()).expect("reads");
            let super::Picked::Environment(imported) = picked else {
                panic!("an environment file is not a collection")
            };
            let _ = crate::app::update::update(
                &mut state,
                crate::message::Message::Import(super::ImportMsg::EnvironmentImported(imported)),
            );
        }
        assert_eq!(state.environments.len(), 2);
        assert!(state.environments[0].is_active && !state.environments[1].is_active);
        assert_ne!(state.environments[0].id, state.environments[1].id);
        assert_eq!(
            state.environments[0].variables["base_url"],
            "https://s.test"
        );
        assert_eq!(
            state.status_message.as_deref(),
            Some("Imported environment \"Staging\" with 1 variable")
        );

        let reloaded = crate::app::boot::load(dir.path().to_path_buf());
        assert_eq!(reloaded.environments.len(), 2, "saved to the database");
    }

    #[test]
    fn a_collection_file_is_still_read_as_a_collection() {
        let file = r#"{"info": {"name": "c"}, "item": []}"#;
        assert!(matches!(
            super::read_picked(file, Default::default()),
            Ok(super::Picked::Collections(_))
        ));
    }

    #[test]
    fn importing_a_postman_file_reports_its_warnings() {
        let postman = r#"{"info":{"name":"Dav","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item":[{"name":"Find","request":{"method":"PROPFIND","url":"https://dav.example/files"}}]}"#;
        let outcome =
            crate::services::import::import_collection(postman).expect("valid Postman file");
        assert!(
            !outcome.warnings.is_empty(),
            "PROPFIND has no Rustman method"
        );
        let dir = TempDir::new("postman-warnings");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let _ = crate::app::update::update(
            &mut state,
            crate::message::Message::Import(super::ImportMsg::CollectionsImported(outcome)),
        );
        assert!(
            state
                .status_message
                .as_deref()
                .is_some_and(|m| m.contains("1 warning"))
        );
    }

    #[test]
    fn an_export_replaces_the_file_whole() {
        let dir = TempDir::new("export");
        let path = dir.path().join("out.json");
        std::fs::write(&path, b"old").unwrap();
        write_atomically(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert!(!dir.path().join("out.json.tmp").exists());
    }

    #[test]
    fn a_failed_export_leaves_the_target_alone() {
        let dir = TempDir::new("export-fail");
        let target = dir.path().join("taken");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("keep"), b"data").unwrap();
        assert!(
            write_atomically(&target, b"new").is_err(),
            "a file can't replace a directory"
        );
        assert_eq!(std::fs::read(target.join("keep")).unwrap(), b"data");
        assert!(
            !dir.path().join("taken.tmp").exists(),
            "the temp file is cleaned up"
        );
    }

    #[test]
    fn an_export_that_still_holds_a_secret_waits_for_confirmation() {
        let dir = TempDir::new("export-scan");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        state.environments = vec![crate::domain::environment::AppEnvironment {
            id: "e".into(),
            name: "Prod".into(),
            variables: [("token".to_owned(), "s3cret \"value\"".to_owned())].into(),
            secret: ["token".to_owned()].into(),
            ..Default::default()
        }];
        let collection = crate::domain::collection::Collection::new("Shop".into());
        let id = collection.id.clone();
        let mut request =
            crate::domain::collection::SavedRequest::new_in(id.clone(), "Orders".into());
        request.body_type = crate::domain::request::BodyType::Text;
        request.body = "typed s3cret \"value\" here".into();
        state.collections = vec![collection];
        state.requests.insert(id.clone(), vec![request]);
        let send = |state: &mut crate::app::AppState, msg| {
            let _ = crate::app::update::update(state, crate::message::Message::Import(msg));
        };
        for export in [
            super::ImportMsg::ExportCollection(id.clone()),
            super::ImportMsg::ExportCollectionJson(id.clone()),
            super::ImportMsg::ExportAllCollections,
        ] {
            send(&mut state, export);
            let held = state.pending_export.as_ref().expect("the export is held");
            assert_eq!(held.names, ["token"]);
            std::hint::black_box(crate::ui::layout::view(&state));
            send(&mut state, super::ImportMsg::HeldExportCancelled);
            assert!(state.pending_export.is_none());
        }

        state.requests.get_mut(&id).unwrap()[0].body = "{{token}}".into();
        send(&mut state, super::ImportMsg::ExportCollection(id));
        assert!(state.pending_export.is_none());
    }
}
