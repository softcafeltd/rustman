//! What the app and the CLI need from storage, whatever backs it.

use std::error::Error;
use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::baseline::StoredBaseline;
use crate::capture::ProxyRule;
use crate::domain::api_spec::ApiSpec;
use crate::domain::collection::{Collection, SavedRequest};
use crate::domain::environment::AppEnvironment;
use crate::domain::group::Group;
use crate::domain::history::HistoryEntry;
use crate::domain::model::AuthSettings;
use crate::load::StoredLoadRun;
use crate::mock::Mock;
use crate::past_run::StoredRun;

/// Everything a workspace holds.
#[derive(Debug, Clone, Default)]
pub struct Workspace {
    /// Oldest first.
    pub collections: Vec<Collection>,
    /// By manual order.
    pub groups: Vec<Group>,
    /// By manual order within each parent.
    pub requests: Vec<SavedRequest>,
    /// By name.
    pub environments: Vec<AppEnvironment>,
    /// The workspace's global variables.
    pub globals: Vec<crate::domain::variable::Variable>,
    /// By import time.
    pub api_specs: Vec<ApiSpec>,
    pub flows: Vec<crate::flow::Flow>,
    pub baselines: Vec<StoredBaseline>,
    pub mocks: Vec<Mock>,
    pub proxy_rules: Vec<ProxyRule>,
}

/// One write to a workspace.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Change {
    /// Adds a collection, or renames the one with its id.
    PutCollection(Collection),
    /// Replaces the workspace's global variables.
    PutGlobals(Vec<crate::domain::variable::Variable>),
    RenameCollection {
        id: String,
        name: String,
    },
    /// Deletes a collection with every group and request in it.
    DeleteCollection {
        id: String,
    },
    /// Adds a group; its id must be new.
    AddGroup(Group),
    RenameGroup {
        id: String,
        name: String,
    },
    /// Replaces the auth of a group's requests and folders.
    SetGroupAuth {
        id: String,
        auth: AuthSettings,
    },
    /// Moves a group under a new parent, at a new position.
    PlaceGroup {
        id: String,
        parent_id: String,
        parent_is_collection: bool,
        sort_order: i64,
    },
    /// Deletes a group with every group and request under it.
    DeleteGroup {
        id: String,
    },
    /// Adds a request, or replaces the one with its id.
    PutRequest(Box<SavedRequest>),
    /// Renames a request without rewriting the rest of it.
    RenameRequest {
        id: String,
        name: String,
    },
    DeleteRequest {
        id: String,
    },
    /// Deletes every request in a collection, keeping the collection.
    DeleteRequestsIn {
        collection_id: String,
    },
    /// Adds an environment or replaces the one with its id. Saving an
    /// active one deactivates the rest.
    PutEnvironment(AppEnvironment),
    /// Makes one environment the only active one, or none.
    ActivateEnvironment {
        id: Option<String>,
    },
    DeleteEnvironment {
        id: String,
    },
    /// Attaches a spec to its collection, replacing the one it had.
    PutFlow(Box<crate::flow::Flow>),
    DeleteFlow {
        id: String,
    },
    /// Keeps a mock, replacing the one its collection had.
    PutMock(Mock),
    DeleteMock {
        id: String,
    },
    /// Replaces the capture proxy's rules, in their order.
    SetProxyRules(Vec<ProxyRule>),
    PutApiSpec(ApiSpec),
    DeleteApiSpec {
        id: String,
    },
    /// Records baselines, replacing the ones for the same request and
    /// environment.
    PutBaselines(Vec<StoredBaseline>),
    /// Keeps a finished run, dropping its collection's oldest runs beyond
    /// [`KEPT_PER_COLLECTION`](crate::past_run::KEPT_PER_COLLECTION).
    PutRun(Box<StoredRun>),
    DeleteRun {
        id: String,
    },
    PutLoadRun(Box<StoredLoadRun>),
    DeleteLoadRun {
        id: String,
    },
}

/// Why a read or write failed, worded for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError(String);

impl StoreError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for StoreError {}

pub trait WorkspaceStore {
    fn load_workspace(&self) -> Result<Workspace, StoreError>;

    /// Applies `changes` in order, all of them or, when one fails, none.
    fn apply(&mut self, changes: &[Change]) -> Result<(), StoreError>;
}

pub trait HistoryStore {
    /// At most `limit` entries, newest first.
    fn recent_history(&self, limit: usize) -> Result<Vec<HistoryEntry>, StoreError>;

    /// Records `entry`. The store may drop its oldest entries to make room,
    /// and leave out request content too large to keep.
    fn append_history(&mut self, entry: HistoryEntry) -> Result<(), StoreError>;

    /// Removes the entry with `id`; an unknown id is not an error.
    fn delete_history_entry(&mut self, id: &str) -> Result<(), StoreError>;

    fn clear_history(&mut self) -> Result<(), StoreError>;
}

pub trait SessionStore {
    /// Replaces the saved session.
    fn save_session<S: Serialize + ?Sized>(&mut self, session: &S) -> Result<(), StoreError>;

    /// The saved session, or `None` before the first save.
    fn load_session<S: DeserializeOwned>(&self) -> Result<Option<S>, StoreError>;
}
