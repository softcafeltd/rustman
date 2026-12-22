//! Imported collections whose ids are already taken. A re-import of a
//! collection that is here may replace it; ids that belong to other
//! collections only ever come in as a copy, so nothing here is overwritten
//! unasked.

use crate::app::AppState;
use crate::app::tree::{insert_collection, root_collection_of, with_fresh_ids};
use crate::domain::group::ImportedCollection;
use crate::message::ClashChoice;
use crate::services::import::{ImportOutcome, ImportedSpec};
use crate::state::sidebar::{Clash, ImportClash};

/// Adds `collections` in order until one clashes; that one waits for an
/// answer with the rest queued behind it. Once all are in, the status line
/// sums up the batch.
pub(super) fn add(state: &mut AppState, outcome: ImportOutcome, mut imported: usize) {
    let ImportOutcome {
        collections,
        mut warnings,
        mut spec,
    } = outcome;
    let mut rest = collections.into_iter();
    while let Some(collection) = rest.next() {
        match clash(state, &collection) {
            None => {
                imported += collection.all_requests().len();
                insert(state, collection, spec.take(), &mut warnings);
            }
            Some(clash) => {
                state.sidebar.import_clash = Some(ImportClash {
                    collection,
                    clash,
                    queued: rest.collect(),
                    imported,
                    warnings,
                    spec,
                });
                return;
            }
        }
    }
    state.status_message = Some(super::import_summary(imported, &warnings));
}

/// Adds `collection`, checked against the `spec` it was made from.
fn insert(
    state: &mut AppState,
    collection: ImportedCollection,
    spec: Option<ImportedSpec>,
    warnings: &mut Vec<String>,
) {
    let id = collection.collection.id.clone();
    insert_collection(state, collection);
    if let Some(ImportedSpec { name, source }) = spec
        && let Err(e) = state.attach_spec(&id, name.clone(), source)
    {
        warnings.push(format!("{name} can't check responses: {e}"));
    }
}

pub(super) fn resolve(state: &mut AppState, choice: ClashChoice) {
    let Some(mut pending) = state.sidebar.import_clash.take() else {
        return;
    };
    let requests = pending.collection.all_requests().len();
    let added = match (choice, &pending.clash) {
        (ClashChoice::Replace, Clash::Replaces { .. }) => {
            let spec = pending.spec.take();
            insert(state, pending.collection, spec, &mut pending.warnings);
            requests
        }
        (ClashChoice::Copy, _) => {
            let copy = as_copy(state, pending.collection);
            let spec = pending.spec.take();
            insert(state, copy, spec, &mut pending.warnings);
            requests
        }
        _ => 0,
    };
    let rest = ImportOutcome {
        collections: pending.queued,
        warnings: pending.warnings,
        spec: None,
    };
    add(state, rest, pending.imported + added);
}

fn clash(state: &AppState, imported: &ImportedCollection) -> Option<Clash> {
    let own = imported.collection.id.as_str();
    let foreign_request = imported.all_requests().iter().any(|r| {
        state
            .requests
            .iter()
            .any(|(collection, reqs)| collection != own && reqs.iter().any(|x| x.id == r.id))
    });
    let foreign_group = imported.all_groups().iter().any(|g| {
        state.groups.iter().any(|x| x.id == g.id)
            && root_collection_of(&state.groups, &g.id).as_deref() != Some(own)
    });
    let foreign_flow = imported.flows.iter().any(|flow| {
        state
            .flows
            .iter()
            .any(|x| x.id == flow.id && x.collection_id != own)
    });
    if foreign_request || foreign_group || foreign_flow {
        return Some(Clash::SharesIds);
    }
    let existing = state.collections.iter().find(|c| c.id == own)?;
    Some(Clash::Replaces {
        name: existing.name.clone(),
        requests: state.requests.get(own).map_or(0, Vec::len),
    })
}

/// `imported` with fresh ids throughout, links between them kept, and
/// " copy" after its name when that name is taken.
fn as_copy(state: &AppState, imported: ImportedCollection) -> ImportedCollection {
    let mut copy = with_fresh_ids(imported);
    if state
        .collections
        .iter()
        .any(|c| c.name == copy.collection.name)
    {
        copy.collection.name.push_str(" copy");
    }
    copy
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{ImportMsg, Message};
    use crate::test_support::TempDir;

    fn app() -> (AppState, TempDir) {
        let dir = TempDir::new("import-clash");
        (crate::app::boot::load(dir.path().to_path_buf()), dir)
    }

    fn import(state: &mut AppState, collections: Vec<ImportedCollection>) {
        let _ = crate::app::update::update(
            state,
            Message::Import(ImportMsg::CollectionsImported(collections.into())),
        );
    }

    fn answer(state: &mut AppState, choice: ClashChoice) {
        let _ =
            crate::app::update::update(state, Message::Import(ImportMsg::ClashResolved(choice)));
    }

    fn ids(state: &AppState, collection: &str) -> Vec<String> {
        let mut ids: Vec<String> = state.requests[collection]
            .iter()
            .map(|r| r.id.clone())
            .collect();
        ids.sort();
        ids
    }

    const SPEC: &str = r#"{"openapi":"3.0.0","info":{"title":"Shop","version":"1"},"paths":{"/a":{"get":{"responses":{"200":{"description":"ok"}}}}}}"#;

    fn import_spec(state: &mut AppState) {
        let outcome = crate::services::import::import_collection(SPEC).unwrap();
        let outcome = super::super::with_spec(outcome, "shop.json".into(), SPEC.into());
        let message = Message::Import(ImportMsg::CollectionsImported(outcome));
        let _ = crate::app::update::update(state, message);
    }

    #[test]
    fn a_collection_made_from_a_spec_is_checked_against_it_whatever_id_it_gets() {
        let (mut state, dir) = app();
        import_spec(&mut state);
        let first = state.collections.last().unwrap().id.clone();
        assert_eq!(state.spec_of(&first).unwrap().name, "shop.json");
        assert!(state.contracts.contains_key(&first));

        let mut again = crate::services::import::import_collection(SPEC).unwrap();
        again.collections[0].collection.id.clone_from(&first);
        let again = super::super::with_spec(again, "again.json".into(), SPEC.into());
        for (choice, specs) in [(ClashChoice::Skip, 1), (ClashChoice::Copy, 2)] {
            let message = Message::Import(ImportMsg::CollectionsImported(again.clone()));
            let _ = crate::app::update::update(&mut state, message);
            assert_eq!(state.api_specs.len(), 1, "waits for the answer");
            answer(&mut state, choice);
            assert_eq!(state.api_specs.len(), specs);
            assert_eq!(state.spec_of(&first).unwrap().name, "shop.json");
        }
        let message = Message::Import(ImportMsg::CollectionsImported(again));
        let _ = crate::app::update::update(&mut state, message);
        answer(&mut state, ClashChoice::Replace);
        assert_eq!(state.spec_of(&first).unwrap().name, "again.json");
        assert_eq!(state.api_specs.len(), 2);
        drop(state);
        let reloaded = crate::app::boot::load(dir.path().to_path_buf());
        assert_eq!(reloaded.api_specs.len(), 2);
    }

    #[test]
    fn the_import_dialog_can_switch_it_off() {
        let (mut state, _dir) = app();
        state.import_dialog_open = true;
        assert!(state.keeps_imported_spec);
        crate::test_window::TestWindow::new().save(&state, "import_dialog");
        let toggled = Message::Import(ImportMsg::KeepSpecToggled);
        let _ = crate::app::update::update(&mut state, toggled);
        assert!(!state.keeps_imported_spec);
    }

    #[test]
    fn only_a_spec_is_kept_as_one() {
        let original = rustman_testkit::sample_collection();
        let outcome = super::super::with_spec(vec![original].into(), "a".into(), "{}".into());
        assert_eq!(outcome.spec, None);
    }

    #[test]
    fn a_re_import_asks_before_replacing_the_collection_here() {
        let (mut state, _dir) = app();
        let original = rustman_testkit::sample_collection();
        let id = original.collection.id.clone();
        import(&mut state, vec![original.clone()]);
        let mut changed = original.clone();
        changed.requests.truncate(1);
        changed.groups.clear();
        import(&mut state, vec![changed]);
        let pending = state.sidebar.import_clash.as_ref().expect("asks first");
        assert_eq!(
            pending.clash,
            Clash::Replaces {
                name: "Storefront API".into(),
                requests: original.all_requests().len()
            }
        );
        assert_eq!(
            state.requests[&id].len(),
            original.all_requests().len(),
            "nothing replaced yet"
        );
        answer(&mut state, ClashChoice::Replace);
        assert_eq!(state.requests[&id].len(), 1);
        assert!(state.sidebar.import_clash.is_none());
    }

    #[test]
    fn an_imported_collection_exports_with_its_variables_and_scripts() {
        let (mut state, dir) = app();
        let text = include_str!(
            "../../../../crates/rustman-formats/tests/fixtures/postman-v2.1-scripted.json"
        );
        let original = crate::services::import::import_collection(text)
            .unwrap()
            .collections
            .remove(0);
        import(&mut state, vec![original.clone()]);
        drop(state.db());

        let reloaded = crate::app::boot::load(dir.path().to_path_buf());
        let stored = reloaded
            .collections
            .iter()
            .find(|c| c.id == original.collection.id)
            .expect("saved");
        assert_eq!(stored.variables, original.collection.variables);
        assert_eq!(stored.passthrough, original.collection.passthrough);

        let rebuilt = crate::app::tree::collection_from_state(&reloaded, stored);
        let exported = crate::services::import::postman::export(
            &rebuilt,
            crate::services::import::ExportOptions {
                include_secrets: true,
            },
        );
        let exported: serde_json::Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(exported["variable"][0]["key"], "base_url");
        assert_eq!(exported["event"][0]["listen"], "prerequest");
        assert!(
            exported
                .to_string()
                .contains("pm.environment.set('last_order', body.id);")
        );
    }

    #[test]
    fn a_copy_keeps_what_the_file_held_under_the_new_ids() {
        let (mut state, _dir) = app();
        let text = include_str!(
            "../../../../crates/rustman-formats/tests/fixtures/postman-v2.1-scripted.json"
        );
        let original = crate::services::import::import_collection(text)
            .unwrap()
            .collections
            .remove(0);
        let original_kept = original.collection.passthrough.items.len();
        assert!(original_kept >= 2);
        import(&mut state, vec![original.clone()]);
        import(&mut state, vec![original.clone()]);
        answer(&mut state, ClashChoice::Copy);

        let copy = state
            .collections
            .iter()
            .find(|c| c.id != original.collection.id)
            .expect("a copy");
        assert_eq!(copy.passthrough.items.len(), original_kept);
        let live: Vec<&str> = state.requests[&copy.id]
            .iter()
            .map(|r| r.id.as_str())
            .chain(state.groups.iter().map(|g| g.id.as_str()))
            .collect();
        assert!(
            copy.passthrough
                .items
                .keys()
                .all(|id| live.contains(&id.as_str())),
            "every kept entry points at something in the copy"
        );
        assert_eq!(copy.passthrough.root, original.collection.passthrough.root);
    }

    #[test]
    fn a_copy_gets_fresh_ids_and_keeps_its_folders() {
        let (mut state, _dir) = app();
        let original = rustman_testkit::sample_collection();
        let id = original.collection.id.clone();
        import(&mut state, vec![original.clone()]);
        let before = ids(&state, &id);
        import(&mut state, vec![original.clone()]);
        answer(&mut state, ClashChoice::Copy);
        assert_eq!(ids(&state, &id), before, "the collection here is untouched");
        let copy = state
            .collections
            .iter()
            .find(|c| c.id != id)
            .expect("a second collection");
        assert_eq!(copy.name, "Storefront API copy");
        let copied = &state.requests[&copy.id];
        assert_eq!(copied.len(), before.len());
        assert!(copied.iter().all(|r| !before.contains(&r.id)));
        for request in copied {
            if let Some(group) = &request.group_id {
                assert_eq!(
                    root_collection_of(&state.groups, group).as_deref(),
                    Some(copy.id.as_str()),
                    "folder links follow the copy"
                );
            }
        }
    }

    #[test]
    fn request_ids_of_another_collection_only_come_in_as_a_copy() {
        let (mut state, _dir) = app();
        let original = rustman_testkit::sample_collection();
        let id = original.collection.id.clone();
        import(&mut state, vec![original.clone()]);
        let mut other = original.clone();
        other.collection.id = "other".into();
        other.collection.name = "Other".into();
        import(&mut state, vec![other]);
        assert_eq!(
            state.sidebar.import_clash.as_ref().unwrap().clash,
            Clash::SharesIds
        );
        answer(&mut state, ClashChoice::Replace);
        assert!(
            !state.requests.contains_key("other"),
            "replace isn't offered, so it skips"
        );
        assert_eq!(ids(&state, &id).len(), original.all_requests().len());
    }

    #[test]
    fn collections_after_a_clash_wait_for_its_answer() {
        let (mut state, _dir) = app();
        let original = rustman_testkit::sample_collection();
        import(&mut state, vec![original.clone()]);
        let mut fresh_one = as_copy(&state, original.clone());
        fresh_one.collection.name = "Fresh".into();
        let fresh_id = fresh_one.collection.id.clone();
        import(&mut state, vec![original, fresh_one]);
        assert!(!state.collections.iter().any(|c| c.id == fresh_id));
        answer(&mut state, ClashChoice::Skip);
        assert!(state.collections.iter().any(|c| c.id == fresh_id));
        let fresh_requests = state.requests[&fresh_id].len();
        assert_eq!(
            state.status_message,
            Some(format!("Imported {fresh_requests} requests")),
            "the skipped one isn't counted"
        );
    }
}
