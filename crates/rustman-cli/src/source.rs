use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rustman_core::baseline::{Snapshot, StoredBaseline};
use rustman_core::batch::BaselineMode;
use rustman_core::contract::ContractHandle;
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::group::ImportedCollection;
use rustman_core::domain::model::Scripts;
use rustman_core::mock::Mock;
use rustman_core::store::{Change, SessionStore, Workspace, WorkspaceStore};
use rustman_formats::import::import_collection;
use rustman_store::SqliteStore;
use rustman_store::vault::{self, KeyStore, MemoryKeyStore, OsKeyring, VaultStatus};
use serde::Deserialize;

use crate::args::RunOptions;

/// The collections to run and the environment to run them with.
pub(crate) struct Loaded {
    pub(crate) collections: Vec<ImportedCollection>,
    /// The app's global scripts, for a collection saved in the app.
    pub(crate) global: Scripts,
    /// The `--env` environment, or an empty one, with the `--var`s set. It
    /// lives for the whole run, so what one request's scripts set, the next
    /// one reads.
    pub(crate) env: AppEnvironment,
    /// The app's global variables, for a run that reads the app's data.
    pub(crate) globals: Vec<rustman_core::domain::variable::Variable>,
    /// The API contract to check each collection's responses against, by
    /// collection id.
    pub(crate) contracts: HashMap<String, ContractHandle>,
    /// The recorded responses of the run's environment, by request id.
    pub(crate) baselines: HashMap<String, Snapshot>,
    /// Which environment's baselines these are; empty for all of them.
    pub(crate) baseline_env_id: String,
    /// The mock kept for a collection saved in the app.
    pub(crate) mock: Option<Mock>,
}

pub(crate) fn load(options: &RunOptions) -> Result<Loaded, String> {
    let file = Path::new(&options.source);
    let from_file = file.is_file();
    let saved = if from_file && options.env.is_none() {
        None
    } else {
        Some(saved_data(&data_dir(options), options.vault)?)
    };
    let workspace = saved.as_ref().map(|(ws, _)| ws);
    let (collections, global) = match &saved {
        Some((ws, global)) if !from_file => {
            (vec![saved_collection(ws, &options.source)?], global.clone())
        }
        _ => (collections_in(file)?, Scripts::default()),
    };
    let mut env = match (&options.env, workspace) {
        (Some(name), Some(ws)) => allowed(saved_env(ws, name)?, options)?,
        _ => AppEnvironment {
            id: "rustman-cli".to_owned(),
            name: "rustman-cli".to_owned(),
            variables: Default::default(),
            is_active: true,
            ..Default::default()
        },
    };
    env.variables.extend(options.vars.iter().cloned());
    let contracts = contracts(options, workspace, &collections)?;
    let baseline_env_id = if options.baseline_env && options.env.is_some() {
        env.id.clone()
    } else {
        String::new()
    };
    let baselines = baselines(options, workspace, from_file, &baseline_env_id)?;
    let mock = workspace.filter(|_| !from_file).and_then(|ws| {
        ws.mocks
            .iter()
            .find(|mock| {
                collections
                    .iter()
                    .any(|imported| imported.collection.id == mock.collection_id)
            })
            .cloned()
    });
    Ok(Loaded {
        mock,
        contracts,
        baselines,
        baseline_env_id,
        collections,
        global,
        env,
        globals: workspace.map(|ws| ws.globals.clone()).unwrap_or_default(),
    })
}

fn baselines(
    options: &RunOptions,
    workspace: Option<&Workspace>,
    from_file: bool,
    env_id: &str,
) -> Result<HashMap<String, Snapshot>, String> {
    if options.baseline == BaselineMode::Off {
        return Ok(HashMap::new());
    }
    let Some(workspace) = workspace.filter(|_| !from_file) else {
        return Err(
            "--baseline needs a collection saved in the app: baselines are kept with the saved requests"
                .to_owned(),
        );
    };
    Ok(workspace
        .baselines
        .iter()
        .filter(|stored| stored.env_id == env_id)
        .map(|stored| (stored.snapshot.request_id.clone(), stored.snapshot.clone()))
        .collect())
}

pub(crate) fn record_baselines(
    options: &RunOptions,
    env_id: &str,
    snapshots: Vec<Snapshot>,
) -> Result<usize, String> {
    let data = rustman_store::open_app_data(&data_dir(options)).map_err(|e| e.to_string())?;
    if let Some(why) = data.read_only {
        return Err(format!("the baselines were not saved: {why}"));
    }
    let recorded_at = rustman_core::time::now_millis();
    let count = snapshots.len();
    let stored: Vec<StoredBaseline> = snapshots
        .into_iter()
        .map(|snapshot| StoredBaseline {
            env_id: env_id.to_owned(),
            recorded_at,
            snapshot,
        })
        .collect();
    SqliteStore::from_connection(data.conn)
        .apply(&[Change::PutBaselines(stored)])
        .map_err(|e| e.to_string())?;
    Ok(count)
}

/// `--spec` for every collection, else the specs saved with the collections
/// in the app. Nothing with `--no-contract`.
fn contracts(
    options: &RunOptions,
    workspace: Option<&Workspace>,
    collections: &[ImportedCollection],
) -> Result<HashMap<String, ContractHandle>, String> {
    let mut contracts = HashMap::new();
    if !options.contract {
        return Ok(contracts);
    }
    if let Some(path) = &options.spec {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let contract = rustman_formats::import::swagger::contract(&text)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for imported in collections {
            contracts.insert(
                imported.collection.id.clone(),
                ContractHandle::new(contract.clone()),
            );
        }
        return Ok(contracts);
    }
    for spec in workspace
        .map(|ws| ws.api_specs.as_slice())
        .unwrap_or_default()
    {
        if !collections
            .iter()
            .any(|c| c.collection.id == spec.collection_id)
        {
            continue;
        }
        match rustman_formats::import::swagger::contract(&spec.source) {
            Ok(contract) => {
                contracts.insert(spec.collection_id.clone(), ContractHandle::new(contract));
            }
            Err(e) => eprintln!(
                "rustman-cli: the API spec {} is unusable, so no contract check: {e}",
                spec.name
            ),
        }
    }
    Ok(contracts)
}

fn data_dir(options: &RunOptions) -> PathBuf {
    options.data_dir.clone().unwrap_or_else(|| {
        dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("rustman")
    })
}

/// The app's saved workspace and global scripts. A directory without the
/// app's database is an error rather than a new, empty one.
fn saved_data(data_dir: &Path, use_vault: bool) -> Result<(Workspace, Scripts), String> {
    /// The session fields that hold the global scripts.
    #[derive(Deserialize)]
    struct Session {
        #[serde(default)]
        global_pre_request_script: String,
        #[serde(default)]
        global_test_script: String,
    }
    if !data_dir.join("rustman.db").is_file() {
        return Err(format!(
            "no saved Rustman data in {}; pass --data-dir, or a collection file",
            data_dir.display()
        ));
    }
    let store = SqliteStore::open(data_dir).map_err(|e| e.to_string())?;
    open_vault(&store, data_dir, use_vault)?;
    let workspace = store.load_workspace().map_err(|e| e.to_string())?;
    let global = match store.load_session::<Session>() {
        Ok(Some(session)) => Scripts {
            pre_request: session.global_pre_request_script,
            test: session.global_test_script,
        },
        Ok(None) => Scripts::default(),
        Err(e) => {
            eprintln!("rustman-cli: running without the app's global scripts: {e}");
            Scripts::default()
        }
    };
    Ok((workspace, global))
}

fn open_vault(store: &SqliteStore, data_dir: &Path, use_vault: bool) -> Result<(), String> {
    let conn = store.connection();
    let sealed = vault::is_vault_sealed(conn)?;
    if !use_vault {
        return if sealed {
            Err(format!(
                "the saved data in {} is encrypted; run without --no-vault so its key can be read from the OS keyring",
                data_dir.display()
            ))
        } else {
            Ok(())
        };
    }
    let keys: Box<dyn KeyStore> = match OsKeyring::for_data_dir(data_dir) {
        Ok(keys) => Box::new(keys),
        Err(e) => Box::new(MemoryKeyStore::unavailable(&e.0)),
    };
    match vault::unlock(conn, data_dir, keys.as_ref(), false)? {
        VaultStatus::Locked(locked) => Err(locked.to_string()),
        VaultStatus::Sealed { .. } | VaultStatus::Plaintext { .. } => Ok(()),
    }
}

fn saved_collection(ws: &Workspace, name: &str) -> Result<ImportedCollection, String> {
    let collection = unique(&ws.collections, name, |c| (&c.id, &c.name), "collection")?;
    let requests: Vec<_> = ws
        .requests
        .iter()
        .filter(|r| r.collection_id == collection.id)
        .cloned()
        .collect();
    let flows = ws.flows.iter();
    Ok(ImportedCollection {
        flows: flows
            .filter(|flow| flow.collection_id == collection.id)
            .cloned()
            .collect(),
        ..ImportedCollection::from_parts(collection.clone(), &ws.groups, &requests)
    })
}

fn allowed(env: AppEnvironment, options: &RunOptions) -> Result<AppEnvironment, String> {
    if env.protected && !options.allow_protected {
        return Err(format!(
            "the environment '{}' is protected; pass --allow-protected to run against it",
            env.name
        ));
    }
    Ok(env)
}

fn saved_env(ws: &Workspace, name: &str) -> Result<AppEnvironment, String> {
    unique(&ws.environments, name, |e| (&e.id, &e.name), "environment").cloned()
}

/// The one item whose id or name is `wanted`.
fn unique<'a, T>(
    items: &'a [T],
    wanted: &str,
    id_and_name: impl Fn(&T) -> (&String, &String),
    what: &str,
) -> Result<&'a T, String> {
    let mut matches = items.iter().filter(|item| {
        let (id, name) = id_and_name(item);
        id == wanted || name == wanted
    });
    match (matches.next(), matches.next()) {
        (Some(item), None) => Ok(item),
        (None, _) => Err(format!("no saved {what} is called '{wanted}'")),
        (Some(_), Some(_)) => Err(format!(
            "more than one saved {what} is called '{wanted}'; use its id"
        )),
    }
}

fn collections_in(file: &Path) -> Result<Vec<ImportedCollection>, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let outcome = import_collection(&text)?;
    for warning in &outcome.warnings {
        eprintln!("rustman-cli: {}: {warning}", file.display());
    }
    Ok(outcome.collections)
}
