//! A mock of a collection: which request an incoming call matches and which
//! saved example answers it. Pure; `rustman-serve` does the listening.

mod respond;
mod routes;
mod template;

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use respond::{CALLER_CODE, CALLER_NAME, MockEngine, MockResponse, Outcome};
pub use routes::{Incoming, Route, RouteTable, Routed};

/// The mock kept for one collection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mock {
    pub id: String,
    pub collection_id: String,
    /// `None` takes a free port at each start.
    pub port: Option<u16>,
    pub options: MockOptions,
    /// Starts with the app.
    pub auto_start: bool,
}

impl Mock {
    pub fn new(collection_id: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            collection_id,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MockOptions {
    /// Put before every request's path, like `/v1`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base_path: String,
    #[serde(skip_serializing_if = "Latency::is_none")]
    pub latency: Latency,
    /// Lets pages of any origin read the answers.
    pub cors: bool,
    /// Answers calls that no example is for from the collection's API spec.
    pub use_spec: bool,
    /// Refuses calls the API spec does not allow.
    pub validate: bool,
    /// By request id: the params and headers a call must also carry.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub matchers: BTreeMap<String, Matchers>,
}

impl Default for MockOptions {
    fn default() -> Self {
        Self {
            base_path: String::new(),
            latency: Latency::default(),
            cors: true,
            use_spec: true,
            validate: false,
            matchers: BTreeMap::new(),
        }
    }
}

impl MockOptions {
    /// The base path as it starts every route: `/v1`, or nothing.
    pub fn base_prefix(&self) -> String {
        let base = self.base_path.trim().trim_matches('/');
        if base.is_empty() {
            String::new()
        } else {
            format!("/{base}")
        }
    }

    /// Where requests reach a mock listening on `port`.
    pub fn base_url(&self, port: u16) -> String {
        format!("http://127.0.0.1:{port}{}", self.base_prefix())
    }
}

/// Names of a request's enabled params and headers whose values a call has
/// to carry to match it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Matchers {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
}

/// How long an answer waits: a fixed time when both ends are equal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Latency {
    pub min_ms: u32,
    pub max_ms: u32,
}

impl Latency {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// A wait within the range, chosen by `random`.
    pub fn pick(self, random: u64) -> Duration {
        let (low, high) = (
            u64::from(self.min_ms.min(self.max_ms)),
            u64::from(self.min_ms.max(self.max_ms)),
        );
        Duration::from_millis(low + random % (high - low + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latency_stays_in_its_range_whichever_end_is_larger() {
        for (min_ms, max_ms) in [(10, 20), (20, 10)] {
            let latency = Latency { min_ms, max_ms };
            for random in [0, 5, 10, 11, u64::MAX] {
                let ms = latency.pick(random).as_millis();
                assert!((10..=20).contains(&ms), "{ms}");
            }
        }
        assert_eq!(Latency::default().pick(u64::MAX), Duration::ZERO);
    }

    #[test]
    fn options_missing_from_stored_json_take_their_defaults() {
        let options: MockOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(options, MockOptions::default());
        assert!(options.cors);
        assert_eq!(
            serde_json::to_string(&options).unwrap(),
            r#"{"cors":true,"use_spec":true,"validate":false}"#
        );
    }
}
