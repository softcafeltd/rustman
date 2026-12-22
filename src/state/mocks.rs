use std::cell::Cell;
use std::collections::{HashMap, VecDeque};

use rustman_core::mock::Mock;
use rustman_serve::MockServer;
use tokio_util::sync::CancellationToken;

/// Calls listed in the panel; older ones are dropped.
pub const HITS_KEPT: usize = 200;

/// The environment variable that points requests at a mock.
pub const BASE_URL_VARIABLE: &str = "mockUrl";

/// A server that was started and has not reported its end.
#[derive(Debug)]
pub struct RunningMock {
    pub generation: u64,
    pub server: MockServer,
    pub cancel: CancellationToken,
    /// `None` until it listens.
    pub port: Option<u16>,
}

/// The settings of one mock as typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockForm {
    pub collection_id: String,
    pub port: String,
    pub base_path: String,
    pub min_ms: String,
    pub max_ms: String,
}

impl MockForm {
    pub fn of(mock: &Mock) -> Self {
        let latency = mock.options.latency;
        let ms = |ms: u32| {
            if latency.is_none() {
                String::new()
            } else {
                ms.to_string()
            }
        };
        Self {
            collection_id: mock.collection_id.clone(),
            port: mock.port.map(|port| port.to_string()).unwrap_or_default(),
            base_path: mock.options.base_path.clone(),
            min_ms: ms(latency.min_ms),
            max_ms: ms(latency.max_ms),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockField {
    Port,
    BasePath,
    MinMs,
    MaxMs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatcherKind {
    Param,
    Header,
}

/// A call a mock answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub id: u64,
    pub collection_id: String,
    pub method: String,
    pub path: String,
    pub request_id: Option<String>,
    pub status: u16,
    pub ms: u64,
}

impl Hit {
    /// Nothing in the collection is for this call, so a request can be made
    /// from it.
    pub fn is_unknown(&self) -> bool {
        self.request_id.is_none() && self.status == 404
    }
}

#[derive(Debug, Default)]
pub struct MocksState {
    /// By collection id.
    pub running: HashMap<String, RunningMock>,
    pub errors: HashMap<String, String>,
    /// Newest first.
    pub hits: VecDeque<Hit>,
    /// The mock whose settings are open.
    pub form: Option<MockForm>,
    /// Numbers servers and hits.
    counter: u64,
    collections_changed: Cell<bool>,
}

impl MocksState {
    pub fn next_number(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    pub fn note_collections_changed(&self) {
        self.collections_changed.set(true);
    }

    pub fn take_collections_changed(&self) -> bool {
        self.collections_changed.take()
    }

    pub fn log(&mut self, hit: Hit) {
        self.hits.push_front(hit);
        self.hits.truncate(HITS_KEPT);
    }

    pub fn is_running(&self, collection_id: &str) -> bool {
        self.running.contains_key(collection_id)
    }

    /// The port `mock` answers on: the one it listens on, else its fixed one.
    pub fn port_of(&self, collection_id: &str, mock: Option<&Mock>) -> Option<u16> {
        match self.running.get(collection_id) {
            Some(running) => running.port,
            None => mock.and_then(|mock| mock.port),
        }
    }
}
