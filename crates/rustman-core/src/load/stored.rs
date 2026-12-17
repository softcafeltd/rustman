use serde::{Deserialize, Serialize};

use super::metrics::LoadSummary;
use super::plan::{LoadPlan, Profile};

pub const KEPT_LOAD_RUNS: usize = 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoadSetup {
    pub profile: Profile,
    pub think_time_ms: u64,
    pub scripts: bool,
    pub env_id: String,
    pub request_ids: Vec<String>,
    pub thresholds: Vec<String>,
}

impl LoadPlan {
    pub fn setup(&self) -> LoadSetup {
        LoadSetup {
            profile: self.profile.clone(),
            think_time_ms: u64::try_from(self.think_time.as_millis()).unwrap_or(u64::MAX),
            scripts: self.scripts,
            env_id: self.env.id.clone(),
            request_ids: self.requests.iter().map(|r| r.id.clone()).collect(),
            thresholds: self.thresholds.iter().map(|t| t.text.clone()).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredLoadRun {
    pub id: String,
    pub collection_id: String,
    pub started_at: i64,
    pub setup: LoadSetup,
    pub summary: LoadSummary,
}

impl StoredLoadRun {
    pub fn new(
        collection_id: String,
        started_at: i64,
        setup: LoadSetup,
        summary: LoadSummary,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            collection_id,
            started_at,
            setup,
            summary,
        }
    }
}
