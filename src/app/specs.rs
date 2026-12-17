//! The API specs collections are checked against, and the contracts built
//! from them.

use std::collections::HashMap;

use rustman_core::contract::ContractHandle;
use rustman_core::store::Change;

use crate::domain::api_spec::{ApiSpec, SpecFormat};
use crate::services::import::swagger;

use super::AppState;

pub(crate) fn contracts_from(specs: &[ApiSpec]) -> HashMap<String, ContractHandle> {
    specs
        .iter()
        .filter_map(|spec| match swagger::contract(&spec.source) {
            Ok(contract) => Some((spec.collection_id.clone(), ContractHandle::new(contract))),
            Err(e) => {
                eprintln!(
                    "rustman: the API spec {} is unusable, so no contract check: {e}",
                    spec.name
                );
                None
            }
        })
        .collect()
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

impl AppState {
    pub(crate) fn spec_of(&self, collection_id: &str) -> Option<&ApiSpec> {
        self.api_specs
            .iter()
            .find(|s| s.collection_id == collection_id)
    }

    /// Makes `source` the collection's spec, after checking it reads as one.
    pub(crate) fn attach_spec(
        &mut self,
        collection_id: &str,
        name: String,
        source: String,
    ) -> Result<SpecFormat, String> {
        if !self.collections.iter().any(|c| c.id == collection_id) {
            return Err("that collection no longer exists".to_owned());
        }
        let (format, _) = swagger::read_spec(&source)?;
        let contract = swagger::contract(&source)?;
        let spec = ApiSpec::new(collection_id, name, format, source, now_secs());
        self.api_specs.retain(|s| s.collection_id != collection_id);
        self.api_specs.push(spec.clone());
        self.contracts
            .insert(collection_id.to_owned(), ContractHandle::new(contract));
        self.write(vec![Change::PutApiSpec(spec)]);
        Ok(format)
    }

    pub(crate) fn detach_spec(&mut self, collection_id: &str) -> bool {
        let Some(spec) = self.spec_of(collection_id) else {
            return false;
        };
        let id = spec.id.clone();
        self.api_specs.retain(|s| s.id != id);
        self.contracts.remove(collection_id);
        self.write(vec![Change::DeleteApiSpec { id }]);
        true
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::TempDir;

    use super::*;

    const SPEC: &str =
        r#"{"openapi":"3.0.0","paths":{"/a":{"get":{"responses":{"200":{"description":"ok"}}}}}}"#;

    fn app_with_collection() -> (AppState, TempDir, String) {
        let dir = TempDir::new("specs");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let imported = rustman_testkit::sample_collection();
        let id = imported.collection.id.clone();
        crate::app::tree::insert_collection(&mut state, imported);
        (state, dir, id)
    }

    #[test]
    fn attach_replace_and_detach_a_spec() {
        let (mut state, _dir, id) = app_with_collection();
        assert_eq!(
            state.attach_spec(&id, "a.json".into(), SPEC.into()),
            Ok(SpecFormat::OpenApi3)
        );
        assert!(state.contracts.contains_key(&id));
        state
            .attach_spec(
                &id,
                "b.json".into(),
                r#"{"swagger":"2.0","paths":{}}"#.into(),
            )
            .unwrap();
        assert_eq!(state.api_specs.len(), 1);
        assert_eq!(state.spec_of(&id).unwrap().name, "b.json");
        assert!(state.detach_spec(&id));
        assert!(state.api_specs.is_empty() && state.contracts.is_empty());
        assert!(!state.detach_spec(&id));
    }

    #[test]
    fn a_file_that_is_not_a_spec_is_refused_and_nothing_changes() {
        let (mut state, _dir, id) = app_with_collection();
        assert!(state.attach_spec(&id, "x".into(), "{}".into()).is_err());
        assert!(state.attach_spec("gone", "x".into(), SPEC.into()).is_err());
        assert!(state.api_specs.is_empty());
    }

    #[test]
    fn a_spec_survives_a_restart() {
        let (mut state, dir, id) = app_with_collection();
        state
            .attach_spec(&id, "a.json".into(), SPEC.into())
            .unwrap();
        drop(state);
        let reloaded = crate::app::boot::load(dir.path().to_path_buf());
        assert_eq!(
            reloaded.spec_of(&id).map(|s| s.name.as_str()),
            Some("a.json")
        );
        assert!(reloaded.contracts.contains_key(&id));
    }
}
