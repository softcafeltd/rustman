//! The collection runner: sends a collection's or folder's requests in
//! order on a worker thread, streaming each result back as it lands.

use std::collections::HashSet;
use std::time::Duration;

use iced::Task;
use iced::futures::SinkExt;
use rustman_core::batch::{BaselineMode, Batch, Plan};
use rustman_core::domain::collection::{Collection, SavedRequest};
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::group::{Group, ImportedGroup};
use rustman_core::domain::model::Scripts;
use rustman_core::past_run::{KEPT_PER_COLLECTION, RunSummary, StoredItem, StoredRun};
use rustman_core::run::{Runner, SendOptions};
use rustman_core::store::{Change, StoreError};
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::message::{Message, ReportFormat, RunChanges, RunnerMsg};
use crate::services::http::ReqwestTransport;
use crate::state::protection::{acknowledgement_needed, is_unacknowledged};
use crate::state::runner::{
    BODY_KEPT, DataFile, MAX_DATA_ROWS, RunItem, RunOptions, RunPhase, RunResult, RunnerState,
};
use crate::state::sidebar::AuthTarget;

pub(super) fn handle(state: &mut AppState, msg: RunnerMsg) -> Task<Message> {
    match msg {
        RunnerMsg::Opened(target) => {
            if let Some(collection_id) = open(state, target) {
                return load_past_runs(state, collection_id);
            }
        }
        RunnerMsg::OpenedSelected(ids) => {
            if let Some(collection_id) = open_selected(state, &ids) {
                return load_past_runs(state, collection_id);
            }
        }
        RunnerMsg::PastRunsLoaded {
            collection_id,
            runs,
        } => match runs {
            Ok(runs) => {
                if let Some(runner) = state
                    .runner
                    .as_mut()
                    .filter(|r| r.collection_id == collection_id)
                {
                    runner.past_runs = runs;
                }
            }
            Err(e) => state.status_message = Some(format!("Couldn't read the saved runs: {e}")),
        },
        RunnerMsg::PastRunOpened(id) => {
            if state.runner.as_ref().is_some_and(|r| !r.is_running()) {
                return read_past_run(state, id);
            }
        }
        RunnerMsg::PastRunLoaded(Ok(Some(run))) => show_past_run(state, *run),
        RunnerMsg::PastRunLoaded(Ok(None)) => {
            state.status_message = Some("That run is no longer saved".to_owned())
        }
        RunnerMsg::PastRunLoaded(Err(e)) => {
            state.status_message = Some(format!("Couldn't read that run: {e}"))
        }
        RunnerMsg::Closed => {
            if let Some(runner) = state.runner.take()
                && let Some(cancel) = runner.cancel
            {
                cancel.cancel();
            }
        }
        RunnerMsg::Started | RunnerMsg::FailedRerun if protected_env(state).is_some() => {
            state.status_message =
                protected_env(state).map(|env| acknowledgement_needed(&env.name));
        }
        RunnerMsg::Started => {
            edit_runner(state, RunnerState::relist);
            let indices = state
                .runner
                .as_ref()
                .map(RunnerState::shown)
                .unwrap_or_default();
            return start(state, indices);
        }
        RunnerMsg::FailedRerun => {
            let indices = state
                .runner
                .as_ref()
                .map(failed_indices)
                .unwrap_or_default();
            return start(state, indices);
        }
        RunnerMsg::Stopped => {
            if let Some(runner) = state.runner.as_mut()
                && runner.is_running()
            {
                if let Some(cancel) = &runner.cancel {
                    cancel.cancel();
                }
                runner.phase = RunPhase::Stopped;
                for item in &mut runner.items {
                    item.running = false;
                }
            }
        }
        RunnerMsg::Repeated { generation, index } => {
            if let Some(runner) = current(state, generation)
                && let Some(item) = runner.items.get(index)
            {
                let again = RunItem {
                    running: false,
                    result: None,
                    ..item.clone()
                };
                runner.items.push(again);
            }
        }
        RunnerMsg::StepStarted { generation, index } => {
            if let Some(item) = current(state, generation).and_then(|r| r.items.get_mut(index)) {
                item.running = true;
            }
        }
        RunnerMsg::StepDone {
            generation,
            index,
            result,
        } => {
            if let Some(runner) = current(state, generation) {
                if let Some(item) = runner.items.get_mut(index) {
                    item.running = false;
                    item.result = Some(result);
                    runner.done_order.push(index);
                }
                runner.selected.get_or_insert(index);
            }
        }
        RunnerMsg::Finished {
            generation,
            changes,
        } => finish(state, generation, *changes),
        RunnerMsg::Selected(index) => {
            if let Some(runner) = state.runner.as_mut() {
                runner.selected = Some(index);
            }
        }
        RunnerMsg::DelayChanged(text) => edit_options(state, |o| {
            if text.chars().all(|c| c.is_ascii_digit()) {
                o.delay_text = text;
            }
        }),
        RunnerMsg::StopOnFailureToggled => {
            edit_options(state, |o| o.stop_on_failure = !o.stop_on_failure)
        }
        RunnerMsg::KeepChangesToggled => edit_options(state, |o| o.keep_changes = !o.keep_changes),
        RunnerMsg::FilterChanged(text) => edit_options(state, |o| o.filter = text),
        RunnerMsg::EnvironmentChosen(id) => edit_options(state, |o| {
            o.env_id = (!id.is_empty()).then_some(id);
            o.acknowledged_env = None;
        }),
        RunnerMsg::ProtectionAcknowledged => edit_options(state, |o| {
            o.acknowledged_env = match o.acknowledged_env {
                Some(_) => None,
                None => o.env_id.clone(),
            }
        }),
        RunnerMsg::ExportRequested(format) => return export(state, format),
        RunnerMsg::DataPick => {
            if state.runner.as_ref().is_some_and(|r| !r.is_running()) {
                return pick_data_file();
            }
        }
        RunnerMsg::DataLoaded(Ok(data)) => {
            edit_runner(state, |runner| {
                runner.options.data = Some(data);
                runner.relist();
            });
        }
        RunnerMsg::DataLoaded(Err(e)) => state.status_message = Some(e),
        RunnerMsg::DataCleared => edit_runner(state, |runner| {
            runner.options.data = None;
            runner.relist();
        }),
        RunnerMsg::BaselineChosen(mode) => edit_options(state, |o| o.baseline = mode),
        RunnerMsg::BaselineAccepted(index) => accept_baseline(state, index),
        RunnerMsg::IgnorePathsChanged(text) => {
            edit_runner(state, |runner| runner.ignore_paths_text.clone_from(&text));
            edit_rules(state, |rules| rules.ignore_paths = split_list(&text));
        }
        RunnerMsg::IgnoreHeadersChanged(text) => {
            edit_runner(state, |runner| runner.ignore_headers_text.clone_from(&text));
            edit_rules(state, |rules| rules.ignore_headers = split_list(&text));
        }
        RunnerMsg::CompareHeadersToggled => edit_rules(state, |rules| {
            rules.compare_headers = !rules.compare_headers
        }),
        RunnerMsg::Exported(result) => {
            state.status_message = Some(match result {
                Ok(path) => format!("Saved the run's report to {path}"),
                Err(e) => format!("Couldn't save the run's report: {e}"),
            });
        }
    }
    Task::none()
}

fn protected_env(state: &AppState) -> Option<&AppEnvironment> {
    let options = &state.runner.as_ref()?.options;
    let env_id = options.env_id.as_ref()?;
    let env = state.environments.iter().find(|e| &e.id == env_id)?;
    is_unacknowledged(env, options.acknowledged_env.as_deref()).then_some(env)
}

/// The runner, when its current run is `generation`.
fn current(state: &mut AppState, generation: u64) -> Option<&mut RunnerState> {
    state.runner.as_mut().filter(|r| r.generation == generation)
}

fn edit_options(state: &mut AppState, edit: impl FnOnce(&mut RunOptions)) {
    if let Some(runner) = state.runner.as_mut()
        && !runner.is_running()
    {
        edit(&mut runner.options);
    }
}

fn edit_runner(state: &mut AppState, edit: impl FnOnce(&mut RunnerState)) {
    if let Some(runner) = state.runner.as_mut()
        && !runner.is_running()
    {
        edit(runner);
    }
}

const MAX_DATA_FILE_BYTES: u64 = 16 * 1024 * 1024;

fn pick_data_file() -> Task<Message> {
    Task::perform(
        async {
            let file = rfd::AsyncFileDialog::new()
                .add_filter("Data", &["csv", "json"])
                .set_title("Choose a data file")
                .pick_file()
                .await?;
            let path = file.path().to_path_buf();
            Some(
                tokio::task::spawn_blocking(move || read_data_file(&path))
                    .await
                    .unwrap_or_else(|e| Err(format!("Could not read the data file: {e}"))),
            )
        },
        |picked| match picked {
            Some(result) => Message::Runner(RunnerMsg::DataLoaded(result)),
            None => Message::App(crate::message::AppMsg::Noop),
        },
    )
}

fn read_data_file(path: &std::path::Path) -> Result<DataFile, String> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let size = std::fs::metadata(path)
        .map_err(|e| format!("Could not read {name}: {e}"))?
        .len();
    if size > MAX_DATA_FILE_BYTES {
        return Err(format!("{name} is larger than 16 MB"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("Could not read {name}: {e}"))?;
    data_file(&name, &text)
}

fn data_file(name: &str, text: &str) -> Result<DataFile, String> {
    let rows = rustman_core::iteration::parse(name, text).map_err(|e| format!("{name}: {e}"))?;
    if rows.len() > MAX_DATA_ROWS {
        return Err(format!(
            "{name} has {} rows; the runner lists at most {MAX_DATA_ROWS}. Use rustman-cli run --data for more",
            rows.len()
        ));
    }
    Ok(DataFile {
        name: name.to_owned(),
        rows,
    })
}

fn failed_indices(runner: &RunnerState) -> Vec<usize> {
    runner
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.result.as_ref().is_some_and(|r| !r.outcome.passed))
        .map(|(index, _)| index)
        .collect()
}

/// The requests of `group`'s subtree, in the order the sidebar lists them.
pub(super) fn requests_in<'a>(group: &'a ImportedGroup, out: &mut Vec<&'a SavedRequest>) {
    out.extend(&group.requests);
    for child in &group.groups {
        requests_in(child, out);
    }
}

pub(super) fn find_group<'a>(groups: &'a [ImportedGroup], id: &str) -> Option<&'a ImportedGroup> {
    groups.iter().find_map(|g| {
        if g.id == id {
            Some(g)
        } else {
            find_group(&g.groups, id)
        }
    })
}

/// The collection a folder sits in, walking up its parents.
pub(super) fn collection_of_group(groups: &[Group], id: &str) -> Option<String> {
    let mut current = groups.iter().find(|g| g.id == id)?;
    for _ in 0..=groups.len() {
        if current.parent_is_collection {
            return Some(current.parent_id.clone());
        }
        current = groups.iter().find(|g| g.id == current.parent_id)?;
    }
    None
}

/// Opens the runner on `target`; the id of its collection, or `None` when
/// there is nothing to open.
fn open(state: &mut AppState, target: AuthTarget) -> Option<String> {
    state.sidebar.context_menu = None;
    let (collection_id, group_id) = match target {
        AuthTarget::Collection(id) => (id, None),
        AuthTarget::Group(id) => match collection_of_group(&state.groups, &id) {
            Some(collection_id) => (collection_id, Some(id)),
            None => return None,
        },
    };
    if let Some(previous) = state.runner.take()
        && let Some(cancel) = previous.cancel
    {
        cancel.cancel();
    }
    let collection = state.collections.iter().find(|c| c.id == collection_id)?;
    let tree = crate::app::tree::collection_from_state(state, collection);
    let mut requests: Vec<&SavedRequest> = Vec::new();
    let title = match group_id.as_deref() {
        None => {
            requests = tree.all_requests();
            collection.name.clone()
        }
        Some(id) => {
            let group = find_group(&tree.groups, id)?;
            requests_in(group, &mut requests);
            format!("{} / {}", collection.name, group.name)
        }
    };
    let rules = collection.baseline_rules.clone();
    let templates: Vec<RunItem> = requests
        .into_iter()
        .map(|r| RunItem {
            request_id: r.id.clone(),
            name: r.name.clone(),
            method: r.method.as_str(),
            running: false,
            result: None,
            iteration: None,
            attempts_allowed: attempts_allowed(r),
        })
        .collect();
    state.runner = Some(RunnerState {
        collection_id: collection_id.clone(),
        title,
        items: templates.clone(),
        templates,
        selected: None,
        options: RunOptions {
            delay_text: String::new(),
            stop_on_failure: false,
            keep_changes: true,
            filter: String::new(),
            env_id: state.active_env().map(|e| e.id.clone()),
            acknowledged_env: None,
            data: None,
            baseline: BaselineMode::Off,
        },
        ignore_paths_text: rules.ignore_paths.join(", "),
        ignore_headers_text: rules.ignore_headers.join(", "),
        phase: RunPhase::Ready,
        generation: 0,
        cancel: None,
        note: None,
        started_at: 0,
        done_order: Vec::new(),
        past_runs: Vec::new(),
    });
    Some(collection_id)
}

fn open_selected(state: &mut AppState, ids: &[String]) -> Option<String> {
    let collections: HashSet<&str> = state
        .requests
        .values()
        .flatten()
        .filter(|request| ids.contains(&request.id))
        .map(|request| request.collection_id.as_str())
        .collect();
    let [collection_id] = collections.into_iter().collect::<Vec<_>>()[..] else {
        state.status_message =
            Some("Select requests from one collection to run them together".to_owned());
        return None;
    };
    let collection_id = collection_id.to_owned();
    open(state, AuthTarget::Collection(collection_id.clone()))?;
    let runner = state.runner.as_mut()?;
    runner.items.retain(|item| ids.contains(&item.request_id));
    runner
        .templates
        .retain(|item| ids.contains(&item.request_id));
    runner.title = format!("{} ({} selected)", runner.title, runner.items.len());
    Some(collection_id)
}

fn attempts_allowed(request: &SavedRequest) -> u32 {
    request
        .retry
        .map_or(1, |retry| u32::from(retry.limited().count) + 1)
}

fn load_past_runs(state: &AppState, collection_id: String) -> Task<Message> {
    let Some(store) = state.store.as_ref() else {
        return Task::none();
    };
    let wanted = collection_id.clone();
    let read = store.read(move |store| {
        rustman_store::list_runs(store.connection(), &wanted).map_err(StoreError::new)
    });
    Task::perform(read, move |runs| {
        Message::Runner(RunnerMsg::PastRunsLoaded {
            collection_id,
            runs,
        })
    })
}

fn read_past_run(state: &AppState, id: String) -> Task<Message> {
    let Some(store) = state.store.as_ref() else {
        return Task::none();
    };
    let read = store.read(move |store| {
        rustman_store::get_run(store.connection(), &id)
            .map(|run| run.map(Box::new))
            .map_err(StoreError::new)
    });
    Task::perform(read, |run| Message::Runner(RunnerMsg::PastRunLoaded(run)))
}

/// Lists a saved run's requests with how they went, under the environment and
/// data rows it used, so "Run failed again" repeats exactly its failures.
fn show_past_run(state: &mut AppState, run: StoredRun) {
    let requests = state
        .requests
        .get(&run.header.collection_id)
        .map_or(&[][..], Vec::as_slice);
    let allowed = |request_id: &str| {
        requests
            .iter()
            .find(|r| r.id == request_id)
            .map_or(1, attempts_allowed)
    };
    let items: Vec<RunItem> = run
        .items
        .iter()
        .map(|item| RunItem {
            request_id: item.request_id.clone(),
            name: item.outcome.name.clone(),
            method: item.outcome.method,
            running: false,
            result: Some(Box::new(RunResult {
                outcome: item.outcome.clone(),
                body: String::new(),
                body_cut: false,
                logs: Vec::new(),
                baseline: None,
            })),
            iteration: item.iteration,
            attempts_allowed: allowed(&item.request_id),
        })
        .collect();
    let env_id = state
        .environments
        .iter()
        .any(|e| e.id == run.header.env_id)
        .then(|| run.header.env_id.clone());
    let summary = run.header.summary;
    let Some(runner) = state
        .runner
        .as_mut()
        .filter(|r| !r.is_running() && r.collection_id == run.header.collection_id)
    else {
        return;
    };
    runner.options.env_id = env_id;
    runner.options.acknowledged_env = None;
    runner.options.data = summary.data_row_count.map(|count| DataFile {
        name: summary.data_name.clone().unwrap_or_default(),
        rows: (0..count)
            .map(|row| summary.data_rows.get(&row).cloned().unwrap_or_default())
            .collect(),
    });
    runner.items = items;
    runner.selected = None;
    runner.note = summary.note;
    runner.phase = RunPhase::Finished;
    runner.done_order.clear();
}

/// The current run as it is kept, or `None` when nothing was sent.
fn stored_run(runner: &RunnerState, env_id: &str) -> Option<StoredRun> {
    let items: Vec<StoredItem> = runner
        .done_order
        .iter()
        .filter_map(|&index| runner.items.get(index))
        .filter_map(|item| {
            let result = item.result.as_ref()?;
            Some(StoredItem {
                request_id: item.request_id.clone(),
                iteration: item.iteration,
                outcome: result.outcome.clone(),
            })
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let note = runner.note.clone().or_else(|| {
        (runner.phase == RunPhase::Stopped).then(|| "Stopped before the end".to_owned())
    });
    let mut summary = RunSummary {
        note,
        ..RunSummary::default()
    };
    if let Some(data) = &runner.options.data {
        summary.data_name = Some(data.name.clone());
        summary.data_row_count = Some(data.rows.len());
        for row in items.iter().filter_map(|item| item.iteration) {
            if let Some(values) = data.rows.get(row) {
                summary.data_rows.insert(row, values.clone());
            }
        }
    }
    Some(StoredRun::new(
        runner.collection_id.clone(),
        env_id.to_owned(),
        runner.started_at,
        items,
        summary,
    ))
}

/// What a run needs, copied out of the app so the worker owns it.
struct Job {
    generation: u64,
    cancel: CancellationToken,
    collection: Collection,
    groups: Vec<Group>,
    requests: Vec<(usize, Option<usize>, SavedRequest)>,
    rows: Vec<rustman_core::iteration::Row>,
    batch: Batch,
    runner: Runner<ReqwestTransport>,
    delay: Duration,
    stop_on_failure: bool,
    note: Option<String>,
    /// How many rows the list had when the run began; rows for repeated
    /// requests are appended after them.
    listed: usize,
}

fn start(state: &mut AppState, indices: Vec<usize>) -> Task<Message> {
    let clients = state
        .http()
        .cloned()
        .and_then(|client| Ok((client, state.transport()?)));
    let (client, transport) = match clients {
        Ok(clients) => clients,
        Err(e) => {
            state.status_message = Some(format!("Couldn't set up the HTTP client: {e}"));
            return Task::none();
        }
    };
    let timeout = state.request_timeout();
    let env = state
        .runner
        .as_ref()
        .and_then(|r| r.options.env_id.as_ref())
        .and_then(|id| state.environments.iter().find(|e| &e.id == id))
        .cloned()
        .unwrap_or_else(|| AppEnvironment {
            id: String::new(),
            name: String::new(),
            variables: std::collections::HashMap::new(),
            is_active: false,
            ..Default::default()
        });
    let global_scripts = Scripts {
        pre_request: state.global_pre_request_editor.content(),
        test: state.global_test_editor.content(),
    };
    let globals = state.globals.clone();
    let groups = state.groups.clone();
    let Some(runner_state) = state.runner.as_ref() else {
        return Task::none();
    };
    let Some(collection) = state
        .collections
        .iter()
        .find(|c| c.id == runner_state.collection_id)
        .cloned()
    else {
        return Task::none();
    };
    let saved = state
        .requests
        .get(&collection.id)
        .map_or(&[][..], Vec::as_slice);
    let requests: Vec<(usize, Option<usize>, SavedRequest)> = indices
        .iter()
        .filter_map(|&index| {
            let item = runner_state.items.get(index)?;
            saved
                .iter()
                .find(|r| r.id == item.request_id)
                .map(|r| (index, item.iteration, r.clone()))
        })
        .collect();
    let rows = runner_state
        .options
        .data
        .as_ref()
        .map(|d| d.rows.clone())
        .unwrap_or_default();
    if requests.len() < indices.len() {
        let missing = indices.len() - requests.len();
        state.status_message = Some(format!(
            "{missing} request{} no longer exist and were not run",
            if missing == 1 { "" } else { "s" }
        ));
    }
    if requests.is_empty() {
        return Task::none();
    }
    let Some(runner_state) = state.runner.as_mut() else {
        return Task::none();
    };
    if let Some(previous) = runner_state.cancel.take() {
        previous.cancel();
    }
    runner_state.generation += 1;
    runner_state.started_at = rustman_core::time::now_millis();
    runner_state.done_order.clear();
    runner_state.phase = RunPhase::Running;
    runner_state.note = None;
    let cancel = CancellationToken::new();
    runner_state.cancel = Some(cancel.clone());
    for (index, _, _) in &requests {
        if let Some(item) = runner_state.items.get_mut(*index) {
            item.result = None;
        }
    }
    let mut batch = Batch::new(env);
    batch.fetch = rustman_http::TransportFetch::handle(client.clone());
    batch.contracts.clone_from(&state.contracts);
    batch.baseline = runner_state.options.baseline;
    let baseline_env = runner_state.options.env_id.clone().unwrap_or_default();
    batch.baselines = state
        .baselines
        .values()
        .filter(|stored| stored.env_id == baseline_env)
        .map(|stored| (stored.snapshot.request_id.clone(), stored.snapshot.clone()))
        .collect();
    batch.globals = globals;
    batch.global_scripts = global_scripts;
    let job = Job {
        generation: runner_state.generation,
        cancel,
        collection,
        groups,
        requests,
        rows,
        batch,
        runner: Runner::new(
            transport,
            SendOptions {
                timeout,
                ..SendOptions::default()
            },
        ),
        delay: Duration::from_millis(runner_state.options.delay_ms()),
        stop_on_failure: runner_state.options.stop_on_failure,
        listed: runner_state.items.len(),
        note: None,
    };
    let stream = iced::stream::channel(
        16,
        async move |mut out: iced::futures::channel::mpsc::Sender<RunnerMsg>| {
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let worker = tokio::task::spawn_blocking(move || work(job, &sender));
            while let Some(msg) = receiver.recv().await {
                if out.send(msg).await.is_err() {
                    break;
                }
            }
            let _ = worker.await;
        },
    );
    Task::run(stream, Message::Runner)
}

/// Sends the job's requests one after another until they are done, the run
/// is stopped, or one fails under "stop on failure".
fn work(mut job: Job, out: &tokio::sync::mpsc::UnboundedSender<RunnerMsg>) {
    let generation = job.generation;
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("rustman: the collection runner couldn't start: {e}");
            let _ = out.send(RunnerMsg::Finished {
                generation,
                changes: Box::new(changes(&job)),
            });
            return;
        }
    };
    let host = crate::app::scripting::Engine;
    let mut note = None;
    let mut appended = 0;
    let mut start = 0;
    'passes: while start < job.requests.len() {
        let iteration = job.requests[start].1;
        let end = job.requests[start..]
            .iter()
            .position(|(_, other, _)| *other != iteration)
            .map_or(job.requests.len(), |len| start + len);
        let pass: Vec<(usize, SavedRequest)> = job.requests[start..end]
            .iter()
            .map(|(index, _, saved)| (*index, saved.clone()))
            .collect();
        start = end;
        let mut plan = Plan::new(
            pass.iter()
                .map(|(_, saved)| (saved.id.clone(), saved.name.clone()))
                .collect(),
        );
        let mut ran = vec![false; pass.len()];
        job.batch.iteration = iteration.and_then(|row| {
            Some(rustman_core::iteration::Iteration {
                index: row,
                count: job.rows.len(),
                data: job.rows.get(row)?.clone(),
            })
        });
        loop {
            if job.cancel.is_cancelled() {
                break 'passes;
            }
            let position = match plan.advance() {
                Ok(Some(position)) => position,
                Ok(None) => break,
                Err(e) => {
                    note = Some(e);
                    break 'passes;
                }
            };
            let (item, saved) = &pass[position];
            let index = if std::mem::replace(&mut ran[position], true) {
                let index = job.listed + appended;
                appended += 1;
                let _ = out.send(RunnerMsg::Repeated {
                    generation,
                    index: *item,
                });
                index
            } else {
                *item
            };
            let _ = out.send(RunnerMsg::StepStarted { generation, index });
            let step = runtime.block_on(async {
                tokio::select! {
                    biased;
                    () = job.cancel.cancelled() => None,
                    step = job.batch.run_step(&job.runner, &host, &job.collection, &job.groups, saved) => Some(step),
                }
            });
            let Some(step) = step else {
                break 'passes;
            };
            let passed = step.outcome.passed;
            let next = step.run.next().cloned();
            let _ = out.send(RunnerMsg::StepDone {
                generation,
                index,
                result: Box::new(result_of(step)),
            });
            if job.stop_on_failure && !passed {
                break 'passes;
            }
            if let Err(e) = plan.follow(next.as_ref()) {
                note = Some(e);
                break 'passes;
            }
            if !job.delay.is_zero() {
                runtime.block_on(async {
                    tokio::select! {
                        () = job.cancel.cancelled() => {}
                        () = tokio::time::sleep(job.delay) => {}
                    }
                });
            }
        }
        if plan.stopped_by_script() {
            note = Some("Stopped by script".to_owned());
        }
    }
    job.note = note;
    let _ = out.send(RunnerMsg::Finished {
        generation,
        changes: Box::new(changes(&job)),
    });
}

fn changes(job: &Job) -> RunChanges {
    RunChanges {
        env: job.batch.env.clone(),
        globals: job.batch.globals.clone(),
        collection_vars: job.batch.collection_vars.get(&job.collection.id).cloned(),
        note: job.note.clone(),
        recorded: job.batch.recorded.clone(),
    }
}

fn result_of(step: rustman_core::batch::Step) -> RunResult {
    let response = step.run.response.unwrap_or_default();
    let (body, body_cut) = if response.is_binary {
        (format!("Binary body, {} bytes", response.body_size), false)
    } else {
        let kept = rustman_core::text::head_capped(&response.body, BODY_KEPT);
        (kept.to_owned(), kept.len() < response.body.len())
    };
    let logs = step
        .run
        .pre_request
        .logs
        .into_iter()
        .chain(step.run.tests.logs)
        .collect();
    RunResult {
        outcome: step.outcome,
        body,
        body_cut,
        logs,
        baseline: step.baseline,
    }
}

/// Ends the run `generation` and, when asked, keeps what its scripts set:
/// in the chosen environment, the globals and the collection's variables.
fn finish(state: &mut AppState, generation: u64, changes: RunChanges) {
    let Some(runner) = current(state, generation) else {
        return;
    };
    runner.cancel = None;
    runner.note = changes.note.clone();
    for item in &mut runner.items {
        item.running = false;
    }
    if runner.phase == RunPhase::Running {
        runner.phase = RunPhase::Finished;
    }
    let env_id = runner.options.env_id.clone().unwrap_or_default();
    let collection_id = runner.collection_id.clone();
    let mut writes = Vec::new();
    if let Some(run) = stored_run(runner, &env_id) {
        runner.past_runs.insert(0, run.header.clone());
        runner.past_runs.truncate(KEPT_PER_COLLECTION);
        writes.push(Change::PutRun(Box::new(run)));
    }
    let keeps_changes = runner.options.keep_changes;
    if !changes.recorded.is_empty() {
        writes.push(Change::PutBaselines(store_baselines(
            state,
            &env_id,
            changes.recorded.clone(),
        )));
    }
    if !keeps_changes {
        if !writes.is_empty() {
            state.write(writes);
        }
        return;
    }
    writes.extend(keep_changes(state, &collection_id, changes));
    if !writes.is_empty() {
        state.sidebar.sync_env_rows(&state.environments);
        state.write(writes);
    }
}

/// Takes the variables a run left into the environment, the globals and the
/// collection it ran with, and returns what is to be saved.
pub(super) fn keep_changes(
    state: &mut AppState,
    collection_id: &str,
    changes: RunChanges,
) -> Vec<Change> {
    let mut writes = Vec::new();
    if let Some(env) = state
        .environments
        .iter_mut()
        .find(|e| !changes.env.id.is_empty() && e.id == changes.env.id)
        && env.variables != changes.env.variables
    {
        env.variables = changes.env.variables;
        writes.push(Change::PutEnvironment(env.clone()));
    }
    if state.globals != changes.globals {
        state.globals = changes.globals;
        writes.push(Change::PutGlobals(state.globals.clone()));
    }
    if let Some(vars) = changes.collection_vars
        && let Some(collection) = state.collections.iter_mut().find(|c| c.id == collection_id)
        && collection.variables != vars
    {
        collection.variables = vars;
        writes.push(Change::PutCollection(collection.clone()));
    }
    writes
}

fn store_baselines(
    state: &mut AppState,
    env_id: &str,
    snapshots: Vec<rustman_core::baseline::Snapshot>,
) -> Vec<rustman_core::baseline::StoredBaseline> {
    let recorded_at = rustman_core::time::now_millis();
    snapshots
        .into_iter()
        .map(|snapshot| {
            let stored = rustman_core::baseline::StoredBaseline {
                env_id: env_id.to_owned(),
                recorded_at,
                snapshot,
            };
            state.baselines.insert(
                (stored.snapshot.request_id.clone(), env_id.to_owned()),
                stored.clone(),
            );
            stored
        })
        .collect()
}

fn accept_baseline(state: &mut AppState, index: usize) {
    let Some(runner) = state.runner.as_mut() else {
        return;
    };
    let env_id = runner.options.env_id.clone().unwrap_or_default();
    let Some(result) = runner
        .items
        .get_mut(index)
        .and_then(|item| item.result.as_mut())
    else {
        return;
    };
    let Some(step) = result.baseline.as_mut() else {
        return;
    };
    let current = step.current.clone();
    step.result = Some(rustman_core::baseline::BaselineResult::default());
    if let Some(test) = result
        .outcome
        .tests
        .iter_mut()
        .find(|t| t.name.starts_with("baseline:"))
    {
        test.name = rustman_core::baseline::BaselineResult::default().summary();
        test.passed = true;
    }
    result.outcome.passed = result.outcome.error.is_none()
        && result.outcome.status < 400
        && result.outcome.tests.iter().all(|t| t.passed);
    let stored = store_baselines(state, &env_id, vec![current]);
    state.status_message = Some("Baseline updated to this response".to_owned());
    state.write(vec![Change::PutBaselines(stored)]);
}

fn split_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

fn edit_rules(state: &mut AppState, edit: impl FnOnce(&mut rustman_core::baseline::BaselineRules)) {
    let Some(runner) = state.runner.as_ref().filter(|r| !r.is_running()) else {
        return;
    };
    let collection_id = runner.collection_id.clone();
    let Some(collection) = state.collections.iter_mut().find(|c| c.id == collection_id) else {
        return;
    };
    edit(&mut collection.baseline_rules);
    let saved = collection.clone();
    state.write(vec![Change::PutCollection(saved)]);
}

fn render_report(state: &AppState, format: ReportFormat) -> Option<String> {
    let runner = state.runner.as_ref()?;
    let suite = state
        .collections
        .iter()
        .find(|c| c.id == runner.collection_id)
        .map_or_else(|| runner.title.clone(), |c| c.name.clone());
    let outcomes: Vec<_> = runner
        .items
        .iter()
        .filter_map(|i| i.result.as_ref().map(|r| r.outcome.clone()))
        .collect();
    let entries: Vec<rustman_formats::report::Entry<'_>> = outcomes
        .iter()
        .map(|outcome| rustman_formats::report::Entry {
            suite: &suite,
            outcome,
        })
        .collect();
    Some(match format {
        ReportFormat::Json => rustman_formats::report::json(&entries),
        ReportFormat::Junit => rustman_formats::report::junit(&entries),
        ReportFormat::Har => rustman_formats::har::run(&entries, runner.started_at),
        ReportFormat::Html => {
            rustman_formats::report::html(&format!("Run of {}", runner.title), &entries)
        }
    })
}

fn export(state: &AppState, format: ReportFormat) -> Task<Message> {
    let (Some(runner), Some(report)) = (state.runner.as_ref(), render_report(state, format)) else {
        return Task::none();
    };
    let file_name = format!(
        "{}.{}",
        runner.title.replace(['/', '\\'], "-"),
        format.extension()
    );
    let extension = if format == ReportFormat::Json {
        "json"
    } else {
        format.extension()
    };
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .add_filter(format.filter_name(), &[extension])
                .set_file_name(file_name)
                .set_title("Save the run's report")
                .save_file()
                .await?;
            Some(
                std::fs::write(file.path(), report)
                    .map(|()| file.path().display().to_string())
                    .map_err(|e| e.to_string()),
            )
        },
        |saved| match saved {
            Some(result) => Message::Runner(RunnerMsg::Exported(result)),
            None => Message::App(crate::message::AppMsg::Noop),
        },
    )
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;
    use crate::domain::request::KeyValue;
    use crate::message::RunnerMsg;
    use crate::test_support::{TempDir, complete};

    /// Answers one request per status, in order, returning their heads.
    fn serve(statuses: &'static [u16]) -> (String, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            statuses
                .iter()
                .map(|status| {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(10)))
                        .unwrap();
                    let mut raw = Vec::new();
                    let mut buf = [0; 4096];
                    while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = stream.read(&mut buf).unwrap();
                        assert!(n > 0);
                        raw.extend_from_slice(&buf[..n]);
                    }
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                    );
                    stream.write_all(reply.as_bytes()).unwrap();
                    String::from_utf8_lossy(&raw).to_ascii_lowercase()
                })
                .collect()
        });
        (base, handle)
    }

    fn request(collection: &Collection, name: &str, path: &str, order: i64) -> SavedRequest {
        let mut request = SavedRequest::new_in(collection.id.clone(), name.into());
        request.url = format!("{{{{base}}}}{path}");
        request.sort_order = order;
        request
    }

    fn state_with(
        base: &str,
        requests: Vec<SavedRequest>,
        collection: Collection,
    ) -> (AppState, TempDir) {
        let dir = TempDir::new("runner");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "Local".into(),
            variables: [("base".to_owned(), base.to_owned())].into(),
            is_active: true,
            ..Default::default()
        }];
        state.requests.insert(collection.id.clone(), requests);
        state.write(vec![Change::PutCollection(collection.clone())]);
        state.collections.push(collection);
        (state, dir)
    }

    fn send(state: &mut AppState, msg: RunnerMsg) {
        let task = crate::app::update::update(state, Message::Runner(msg));
        complete(state, task);
    }

    fn statuses(state: &AppState) -> Vec<Option<u16>> {
        let runner = state.runner.as_ref().unwrap();
        runner
            .items
            .iter()
            .map(|i| i.result.as_ref().map(|r| r.outcome.status))
            .collect()
    }

    #[test]
    fn a_collection_runs_in_order_and_what_its_scripts_set_carries_over_and_is_kept() {
        let (base, server) = serve(&[200, 200]);
        let collection = Collection::new("Shop".into());
        let mut first = request(&collection, "First", "/one", 0);
        let mut second = request(&collection, "Second", "/two", 1);
        if cfg!(feature = "js-scripts") {
            first.test_script = "pm.environment.set(\"seen\", \"yes\");".into();
        }
        second.headers = vec![KeyValue {
            key: "X-Seen".into(),
            value: "{{seen}}".into(),
            ..KeyValue::new_empty()
        }];
        let id = collection.id.clone();
        let (mut state, _dir) = state_with(&base, vec![first, second], collection);

        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
        assert!(state.modal_open());
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, RunnerMsg::Started);

        let heads = server.join().unwrap();
        assert!(heads[0].starts_with("get /one"), "{}", heads[0]);
        assert!(heads[1].starts_with("get /two"), "{}", heads[1]);
        assert_eq!(statuses(&state), [Some(200), Some(200)]);
        let runner = state.runner.as_ref().unwrap();
        assert_eq!(runner.phase, RunPhase::Finished);
        assert_eq!(runner.selected, Some(0));
        std::hint::black_box(crate::ui::layout::view(&state));
        if cfg!(feature = "js-scripts") {
            assert!(heads[1].contains("x-seen: yes"), "{}", heads[1]);
            assert_eq!(
                state.environments[0].variables["seen"], "yes",
                "kept after the run"
            );
        } else {
            let second = &state.runner.as_ref().unwrap().items[1];
            assert_eq!(second.result.as_ref().unwrap().outcome.unresolved, ["seen"]);
        }
    }

    #[test]
    fn a_recorded_baseline_is_compared_on_the_next_run_and_can_be_accepted() {
        let (base, server) = serve(&[200, 201, 201]);
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let (mut state, _dir) = state_with(
            &base,
            vec![request(&collection, "One", "/one", 0)],
            collection,
        );
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

        send(&mut state, RunnerMsg::BaselineChosen(BaselineMode::Record));
        send(&mut state, RunnerMsg::Started);
        assert_eq!(state.baselines.len(), 1);
        let recorded = state.baselines.values().next().unwrap();
        assert_eq!(
            (recorded.env_id.as_str(), recorded.snapshot.status),
            ("env", 200)
        );

        send(&mut state, RunnerMsg::BaselineChosen(BaselineMode::Check));
        send(&mut state, RunnerMsg::Started);
        let item = &state.runner.as_ref().unwrap().items[0];
        let result = item.result.as_ref().unwrap();
        assert!(!result.outcome.passed);
        assert_eq!(
            result.outcome.tests[0].name,
            "baseline: status 200 became 201"
        );
        assert!(
            !result
                .baseline
                .as_ref()
                .unwrap()
                .result
                .as_ref()
                .unwrap()
                .is_match()
        );
        std::hint::black_box(crate::ui::layout::view(&state));

        send(&mut state, RunnerMsg::BaselineAccepted(0));
        let item = &state.runner.as_ref().unwrap().items[0];
        assert!(item.result.as_ref().unwrap().outcome.passed);
        assert_eq!(
            state.baselines.values().next().unwrap().snapshot.status,
            201
        );

        send(&mut state, RunnerMsg::Started);
        let item = &state.runner.as_ref().unwrap().items[0];
        assert!(item.result.as_ref().unwrap().outcome.passed);
        server.join().unwrap();
    }

    #[test]
    fn a_finished_run_renders_as_junit_html_and_json() {
        let (base, server) = serve(&[200, 500]);
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let requests = vec![
            request(&collection, "Fine", "/ok", 0),
            request(&collection, "Broken", "/fail", 1),
        ];
        let (mut state, _dir) = state_with(&base, requests, collection);
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
        send(&mut state, RunnerMsg::Started);
        server.join().unwrap();

        let junit = render_report(&state, ReportFormat::Junit).unwrap();
        assert!(
            junit.contains("<testsuite name=\"Shop\" tests=\"2\" failures=\"1\" errors=\"0\""),
            "{junit}"
        );
        let html = render_report(&state, ReportFormat::Html).unwrap();
        assert!(html.contains("2 requests, 1 failed") && html.contains("Broken"));
        let har = render_report(&state, ReportFormat::Har).unwrap();
        assert!(har.contains("\"entries\""), "{har}");
        let json = render_report(&state, ReportFormat::Json).unwrap();
        assert!(json.contains("\"failed\": 1"));
        std::hint::black_box(crate::ui::layout::view(&state));
    }

    #[test]
    fn ignore_rules_typed_in_the_runner_are_saved_on_the_collection() {
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let (mut state, _dir) = state_with(
            "http://127.0.0.1:1",
            vec![request(&collection, "One", "/one", 0)],
            collection,
        );
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

        send(
            &mut state,
            RunnerMsg::IgnorePathsChanged("$.id, $.at,".into()),
        );
        send(
            &mut state,
            RunnerMsg::IgnoreHeadersChanged("x-trace".into()),
        );
        send(&mut state, RunnerMsg::CompareHeadersToggled);

        let rules = &state.collections[0].baseline_rules;
        assert_eq!(rules.ignore_paths, ["$.id", "$.at"]);
        assert_eq!(rules.ignore_headers, ["x-trace"]);
        assert!(rules.compare_headers);
        assert_eq!(
            state.runner.as_ref().unwrap().ignore_paths_text,
            "$.id, $.at,"
        );
    }

    #[test]
    fn stop_at_first_failure_sends_nothing_after_it_and_failed_ones_run_again() {
        let (base, server) = serve(&[500]);
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let requests = vec![
            request(&collection, "Broken", "/fail", 0),
            request(&collection, "Next", "/next", 1),
        ];
        let (mut state, _dir) = state_with(&base, requests, collection);
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
        send(&mut state, RunnerMsg::StopOnFailureToggled);
        send(&mut state, RunnerMsg::Started);
        server.join().unwrap();
        assert_eq!(statuses(&state), [Some(500), None]);
        assert_eq!(state.runner.as_ref().unwrap().counts(), (1, 1));

        let (base, server) = serve(&[200]);
        state.environments[0].variables.insert("base".into(), base);
        send(&mut state, RunnerMsg::FailedRerun);
        server.join().unwrap();
        assert_eq!(
            statuses(&state),
            [Some(200), None],
            "only the failed request ran again"
        );
    }

    fn saved_runs(state: &AppState, collection_id: &str) -> Vec<rustman_core::past_run::RunHeader> {
        rustman_store::list_runs(&state.db(), collection_id).unwrap()
    }

    #[test]
    fn a_finished_run_is_kept_and_listed_in_the_runner() {
        let (base, server) = serve(&[200, 500]);
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let requests = vec![
            request(&collection, "Fine", "/ok", 0),
            request(&collection, "Broken", "/fail", 1),
        ];
        let (mut state, _dir) = state_with(&base, requests, collection);
        send(
            &mut state,
            RunnerMsg::Opened(AuthTarget::Collection(id.clone())),
        );
        assert!(state.runner.as_ref().unwrap().past_runs.is_empty());

        send(&mut state, RunnerMsg::Started);
        server.join().unwrap();

        let kept = saved_runs(&state, &id);
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].summary.total, kept[0].summary.failed), (2, 1));
        assert_eq!(kept[0].env_id, "env");
        assert_eq!(state.runner.as_ref().unwrap().past_runs, kept);
        std::hint::black_box(crate::ui::layout::view(&state));
    }

    #[test]
    fn a_request_that_retries_passes_on_a_later_attempt_and_the_row_says_how_many() {
        let (base, server) = serve(&[503, 503, 200]);
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let mut flaky = request(&collection, "Flaky", "/flaky", 0);
        flaky.retry = Some(rustman_core::retry::Retry {
            count: 3,
            delay_ms: 0,
            backoff: rustman_core::retry::Backoff::Fixed,
            on: rustman_core::retry::RetryOn::default(),
        });
        let (mut state, _dir) = state_with(&base, vec![flaky], collection);
        send(
            &mut state,
            RunnerMsg::Opened(AuthTarget::Collection(id.clone())),
        );

        send(&mut state, RunnerMsg::Started);

        assert_eq!(server.join().unwrap().len(), 3);
        let item = &state.runner.as_ref().unwrap().items[0];
        assert_eq!(item.attempts_allowed, 4);
        let outcome = &item.result.as_ref().unwrap().outcome;
        assert!(outcome.passed);
        assert_eq!((outcome.status, outcome.attempts), (200, 3));
        let stored = rustman_store::get_run(&state.db(), &saved_runs(&state, &id)[0].id)
            .unwrap()
            .unwrap();
        assert_eq!(stored.items[0].outcome.attempts, 3);
        std::hint::black_box(crate::ui::layout::view(&state));
    }

    #[test]
    fn a_protected_environment_blocks_a_run_until_it_is_acknowledged() {
        let (base, server) = serve(&[200]);
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let one = request(&collection, "One", "/one", 0);
        let (mut state, _dir) = state_with(&base, vec![one], collection);
        state.environments[0].protected = true;
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

        for blocked in [RunnerMsg::Started, RunnerMsg::FailedRerun] {
            state.status_message = None;
            send(&mut state, blocked);
            assert_eq!(statuses(&state), [None]);
            assert!(state.status_message.is_some());
        }
        std::hint::black_box(crate::ui::layout::view(&state));

        send(&mut state, RunnerMsg::ProtectionAcknowledged);
        send(&mut state, RunnerMsg::EnvironmentChosen("env".into()));
        send(&mut state, RunnerMsg::Started);
        assert_eq!(
            statuses(&state),
            [None],
            "choosing an environment asks again"
        );

        send(&mut state, RunnerMsg::ProtectionAcknowledged);
        send(&mut state, RunnerMsg::Started);
        assert_eq!(server.join().unwrap().len(), 1);
        assert_eq!(statuses(&state), [Some(200)]);
    }

    #[test]
    fn a_saved_run_opens_and_runs_only_its_failures_again_with_its_environment_and_data_row() {
        let (base, server) = serve(&[200, 500]);
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let mut one = request(&collection, "One", "/one", 0);
        one.headers = vec![KeyValue {
            key: "X-User".into(),
            value: "{{user}}".into(),
            ..KeyValue::new_empty()
        }];
        let (mut state, _dir) = state_with(&base, vec![one], collection);
        state.environments.push(AppEnvironment {
            id: "other".into(),
            name: "Other".into(),
            ..Default::default()
        });
        send(
            &mut state,
            RunnerMsg::Opened(AuthTarget::Collection(id.clone())),
        );
        send(
            &mut state,
            RunnerMsg::DataLoaded(Ok(data_file(
                "users.csv",
                "user
ann
bob
",
            )
            .unwrap())),
        );
        send(&mut state, RunnerMsg::Started);
        server.join().unwrap();
        assert_eq!(statuses(&state), [Some(200), Some(500)]);

        send(&mut state, RunnerMsg::Closed);
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
        send(&mut state, RunnerMsg::EnvironmentChosen("other".into()));
        let run_id = state.runner.as_ref().unwrap().past_runs[0].id.clone();
        send(&mut state, RunnerMsg::PastRunOpened(run_id));

        let runner = state.runner.as_ref().unwrap();
        assert_eq!(runner.phase, RunPhase::Finished);
        assert_eq!(runner.options.env_id.as_deref(), Some("env"));
        assert_eq!(
            runner.options.data.as_ref().map(|d| d.name.as_str()),
            Some("users.csv")
        );
        assert_eq!(statuses(&state), [Some(200), Some(500)]);
        assert_eq!(
            runner.items.iter().map(|i| i.iteration).collect::<Vec<_>>(),
            [Some(0), Some(1)]
        );
        std::hint::black_box(crate::ui::layout::view(&state));

        let (again, server) = serve(&[200]);
        state.environments[0].variables.insert("base".into(), again);
        send(&mut state, RunnerMsg::FailedRerun);
        let heads = server.join().unwrap();

        assert_eq!(heads.len(), 1);
        assert!(heads[0].contains("x-user: bob"), "{}", heads[0]);
        assert_eq!(
            statuses(&state),
            [Some(200), Some(200)],
            "the passed row keeps its old result"
        );
    }

    #[test]
    fn opening_a_run_that_is_gone_says_so() {
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let (mut state, _dir) = state_with(
            "http://127.0.0.1:9",
            vec![request(&collection, "One", "/1", 0)],
            collection,
        );
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

        send(&mut state, RunnerMsg::PastRunOpened("missing".into()));

        assert_eq!(
            state.status_message.as_deref(),
            Some("That run is no longer saved")
        );
    }

    #[test]
    fn a_folder_runs_only_its_requests_and_the_filter_narrows_them() {
        let collection = Collection::new("Shop".into());
        let folder = Group::new(collection.id.clone(), true, "Admin".into(), 0);
        let mut inside = request(&collection, "List users", "/users", 0);
        inside.group_id = Some(folder.id.clone());
        let mut also_inside = request(&collection, "Delete user", "/users/1", 1);
        also_inside.group_id = Some(folder.id.clone());
        let outside = request(&collection, "Health", "/health", 0);
        let (mut state, _dir) = state_with(
            "http://127.0.0.1:9",
            vec![outside, inside, also_inside],
            collection,
        );
        state.groups.push(folder.clone());

        send(&mut state, RunnerMsg::Opened(AuthTarget::Group(folder.id)));
        let runner = state.runner.as_ref().unwrap();
        let names: Vec<&str> = runner.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["List users", "Delete user"]);
        assert!(runner.title.ends_with("/ Admin"));

        send(&mut state, RunnerMsg::FilterChanged("DELETE".into()));
        assert_eq!(state.runner.as_ref().unwrap().shown(), [1]);
    }

    #[test]
    fn results_of_a_replaced_run_are_dropped_and_stopping_and_closing_cancel() {
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let (mut state, _dir) = state_with(
            "http://127.0.0.1:9",
            vec![request(&collection, "One", "/1", 0)],
            collection,
        );
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
        let token = CancellationToken::new();
        {
            let runner = state.runner.as_mut().unwrap();
            runner.generation = 2;
            runner.phase = RunPhase::Running;
            runner.cancel = Some(token.clone());
        }
        let run = rustman_core::run::Run {
            request: SavedRequest::new_in(String::new(), "One".into()).into(),
            pre_request: rustman_core::script::ScriptsOutcome::default(),
            response: None,
            tests: rustman_core::script::ScriptsOutcome::default(),
        };
        let stale = RunResult {
            outcome: rustman_core::batch::Outcome::new("One", String::new(), &run),
            body: String::new(),
            body_cut: false,
            logs: Vec::new(),
            baseline: None,
        };
        send(
            &mut state,
            RunnerMsg::StepDone {
                generation: 1,
                index: 0,
                result: Box::new(stale),
            },
        );
        assert_eq!(statuses(&state), [None]);

        send(&mut state, RunnerMsg::Stopped);
        assert!(token.is_cancelled());
        assert_eq!(state.runner.as_ref().unwrap().phase, RunPhase::Stopped);
        send(&mut state, RunnerMsg::Closed);
        assert!(state.runner.is_none());
        assert!(!state.modal_open());
    }

    #[test]
    fn a_data_file_lists_each_request_per_row_and_sends_each_row_s_values() {
        let (base, server) = serve(&[200, 200]);
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let mut one = request(&collection, "One", "/one", 0);
        one.headers = vec![KeyValue {
            key: "X-User".into(),
            value: "{{user}}".into(),
            ..KeyValue::new_empty()
        }];
        let (mut state, _dir) = state_with(&base, vec![one], collection);
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));

        let data = data_file(
            "users.csv",
            "user
ann
bob
",
        )
        .unwrap();
        send(&mut state, RunnerMsg::DataLoaded(Ok(data)));
        let runner = state.runner.as_ref().unwrap();
        assert_eq!(
            runner.items.iter().map(|i| i.iteration).collect::<Vec<_>>(),
            [Some(0), Some(1)]
        );
        std::hint::black_box(crate::ui::layout::view(&state));

        send(&mut state, RunnerMsg::Started);
        let heads = server.join().unwrap();
        assert!(heads[0].contains("x-user: ann"), "{}", heads[0]);
        assert!(heads[1].contains("x-user: bob"), "{}", heads[1]);
        let runner = state.runner.as_ref().unwrap();
        let passes: Vec<_> = runner
            .items
            .iter()
            .map(|i| i.result.as_ref().unwrap().outcome.iteration)
            .collect();
        assert_eq!(passes, [Some(1), Some(2)]);
        assert!(
            !state.environments[0].variables.contains_key("user"),
            "data never leaks into the environment"
        );
        std::hint::black_box(crate::ui::layout::view(&state));

        send(&mut state, RunnerMsg::DataCleared);
        let runner = state.runner.as_ref().unwrap();
        assert_eq!(runner.items.len(), 1);
        assert_eq!(runner.items[0].iteration, None);
    }

    #[test]
    fn a_bad_or_huge_data_file_is_refused_with_a_reason() {
        assert!(
            data_file(
                "a.csv",
                "a,b
1,2,3
"
            )
            .unwrap_err()
            .contains("row 1")
        );
        assert!(data_file("a.json", "{}").unwrap_err().contains("array"));
        let mut text = String::from(
            "a
",
        );
        text.push_str(
            &"1
"
            .repeat(MAX_DATA_ROWS + 1),
        );
        assert!(
            data_file("big.csv", &text)
                .unwrap_err()
                .contains("rustman-cli")
        );
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let (mut state, _dir) = state_with(
            "http://127.0.0.1:9",
            vec![request(&collection, "One", "/1", 0)],
            collection,
        );
        send(&mut state, RunnerMsg::Opened(AuthTarget::Collection(id)));
        send(&mut state, RunnerMsg::DataLoaded(Err("boom".into())));
        assert_eq!(state.status_message.as_deref(), Some("boom"));
        assert!(state.runner.as_ref().unwrap().options.data.is_none());
    }
}
