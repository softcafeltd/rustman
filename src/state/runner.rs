use rustman_core::batch::Outcome;
use rustman_core::iteration::Row;
use tokio_util::sync::CancellationToken;

/// How much of a response body the runner keeps for its detail pane.
pub const BODY_KEPT: usize = 64 * 1024;

/// The collection runner: what it runs, with which options, and how each
/// request went.
#[derive(Debug)]
pub struct RunnerState {
    pub collection_id: String,
    pub title: String,
    pub items: Vec<RunItem>,
    /// The requests of the run once, which `items` repeats for each data row.
    pub templates: Vec<RunItem>,
    pub selected: Option<usize>,
    pub options: RunOptions,
    pub phase: RunPhase,
    /// Numbers the runs, so results of a replaced or stopped run are dropped.
    pub generation: u64,
    pub cancel: Option<CancellationToken>,
    /// Set when a script stopped the run, or the loop guard did.
    pub note: Option<String>,
    /// The collection's ignore paths and headers as typed, comma separated.
    pub ignore_paths_text: String,
    pub ignore_headers_text: String,
    /// Milliseconds since the Unix epoch when the current run began.
    pub started_at: i64,
    /// The items of the current run, in the order they finished.
    pub done_order: Vec<usize>,
    /// The collection's saved runs, newest first.
    pub past_runs: Vec<rustman_core::past_run::RunHeader>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    /// Milliseconds to wait between requests, as typed.
    pub delay_text: String,
    pub stop_on_failure: bool,
    /// Keep the variables scripts set once the run ends.
    pub keep_changes: bool,
    /// Only requests whose name contains this run.
    pub filter: String,
    /// The environment the run uses; `None` runs without one.
    pub env_id: Option<String>,
    pub acknowledged_env: Option<String>,
    /// Runs the requests once per row of this file.
    pub data: Option<DataFile>,
    pub baseline: rustman_core::batch::BaselineMode,
}

/// A CSV or JSON data file, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataFile {
    pub name: String,
    pub rows: Vec<Row>,
}

/// The most rows the runner lists; `rustman-cli run --data` has no such limit.
pub const MAX_DATA_ROWS: usize = 1000;

impl RunOptions {
    pub fn delay_ms(&self) -> u64 {
        self.delay_text.trim().parse().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunPhase {
    Ready,
    Running,
    Stopped,
    Finished,
}

/// One request in the runner's list.
#[derive(Debug, Clone)]
pub struct RunItem {
    pub request_id: String,
    pub name: String,
    pub method: &'static str,
    pub running: bool,
    pub result: Option<Box<RunResult>>,
    /// The zero-based data row this item runs with.
    pub iteration: Option<usize>,
    /// Times the request may be sent: one more than its retries.
    pub attempts_allowed: u32,
}

/// How a request went, with what the detail pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    pub outcome: Outcome,
    /// The start of the response body, at most [`BODY_KEPT`] bytes.
    pub body: String,
    pub body_cut: bool,
    pub logs: Vec<String>,
    pub baseline: Option<rustman_core::batch::BaselineStep>,
}

impl RunnerState {
    /// Lists the requests once, or once per row of the data file.
    pub fn relist(&mut self) {
        self.selected = None;
        self.items = match &self.options.data {
            None => self.templates.clone(),
            Some(data) => (0..data.rows.len())
                .flat_map(|row| {
                    self.templates.iter().map(move |template| RunItem {
                        iteration: Some(row),
                        ..template.clone()
                    })
                })
                .collect(),
        };
    }

    /// The items whose name contains the filter, by index.
    pub fn shown(&self) -> Vec<usize> {
        let needle = self.options.filter.trim().to_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, item)| needle.is_empty() || item.name.to_lowercase().contains(&needle))
            .map(|(index, _)| index)
            .collect()
    }

    /// `(sent, failed)` over the items that have a result.
    pub fn counts(&self) -> (usize, usize) {
        let done = self.items.iter().filter_map(|item| item.result.as_ref());
        done.fold((0, 0), |(sent, failed), result| {
            (
                sent + usize::from(!result.outcome.skipped),
                failed + usize::from(!result.outcome.passed),
            )
        })
    }

    pub fn is_running(&self) -> bool {
        self.phase == RunPhase::Running
    }
}
