//! A finished collection run as it is kept: which requests ran, with which
//! environment and data rows, and how each went.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::batch::Outcome;
use crate::iteration::Row;

/// How many runs a collection keeps; recording another drops the oldest.
pub const KEPT_PER_COLLECTION: usize = 50;

/// A run's totals, and what a rerun needs besides its items.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSummary {
    /// Requests sent or skipped; a request repeated by a script counts each time.
    pub total: usize,
    pub failed: usize,
    /// Why the run ended early on a script's word, or the loop guard's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The name of the data file the run read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_name: Option<String>,
    /// The rows of that file the items name, by zero-based index, kept so a
    /// rerun reads the same values even when the file is gone.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub data_rows: BTreeMap<usize, Row>,
    /// How many rows the whole file had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_row_count: Option<usize>,
}

/// One request of a run, in the order it ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredItem {
    pub request_id: String,
    /// The zero-based data row it ran with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iteration: Option<usize>,
    pub outcome: Outcome,
}

/// A run without its items, for listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunHeader {
    pub id: String,
    pub collection_id: String,
    /// Empty when the run used no environment.
    pub env_id: String,
    /// Milliseconds since the Unix epoch.
    pub started_at: i64,
    pub finished_at: i64,
    pub summary: RunSummary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRun {
    pub header: RunHeader,
    pub items: Vec<StoredItem>,
}

impl StoredRun {
    /// A run of `collection_id` that took `items`, started at `started_at`
    /// and ending now.
    pub fn new(
        collection_id: String,
        env_id: String,
        started_at: i64,
        items: Vec<StoredItem>,
        mut summary: RunSummary,
    ) -> Self {
        summary.total = items.len();
        summary.failed = items.iter().filter(|item| !item.outcome.passed).count();
        Self {
            header: RunHeader {
                id: uuid::Uuid::new_v4().to_string(),
                collection_id,
                env_id,
                started_at,
                finished_at: crate::time::now_millis(),
                summary,
            },
            items,
        }
    }

    /// The items that failed, in the order they ran.
    pub fn failed(&self) -> impl Iterator<Item = &StoredItem> {
        self.items.iter().filter(|item| !item.outcome.passed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch::TestOutcome;

    fn outcome(name: &str, passed: bool) -> Outcome {
        Outcome {
            name: name.to_owned(),
            method: "POST",
            url: "https://api.test/x".to_owned(),
            status: if passed { 200 } else { 503 },
            duration_ms: 12,
            size: 3,
            error: None,
            tests: vec![TestOutcome {
                name: "status".to_owned(),
                passed,
            }],
            unresolved: Vec::new(),
            iteration: Some(2),
            skipped: false,
            attempts: 3,
            passed,
        }
    }

    fn item(request_id: &str, passed: bool) -> StoredItem {
        StoredItem {
            request_id: request_id.to_owned(),
            iteration: Some(1),
            outcome: outcome(request_id, passed),
        }
    }

    #[test]
    fn totals_are_counted_from_the_items() {
        let run = StoredRun::new(
            "c".into(),
            String::new(),
            5,
            vec![item("a", true), item("b", false), item("c", false)],
            RunSummary::default(),
        );
        assert_eq!(
            (run.header.summary.total, run.header.summary.failed),
            (3, 2)
        );
        let failed: Vec<&str> = run.failed().map(|i| i.request_id.as_str()).collect();
        assert_eq!(failed, ["b", "c"]);
        assert!(run.header.finished_at >= run.header.started_at);
    }

    #[test]
    fn an_item_survives_a_round_trip_through_json() {
        let before = item("a", false);
        let json = serde_json::to_string(&before).unwrap();
        let after: StoredItem = serde_json::from_str(&json).unwrap();
        assert_eq!(after, before);
    }

    #[test]
    fn an_unknown_method_is_refused_rather_than_guessed() {
        let mut json = serde_json::to_value(item("a", true)).unwrap();
        json["outcome"]["method"] = "BREW".into();
        assert!(serde_json::from_value::<StoredItem>(json).is_err());
    }

    #[test]
    fn a_summary_without_data_writes_no_data_fields() {
        let json = serde_json::to_value(RunSummary::default()).unwrap();
        assert_eq!(json, serde_json::json!({ "total": 0, "failed": 0 }));
    }
}
