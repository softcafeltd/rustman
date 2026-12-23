//! Running the flow on a worker thread, its events streamed back.

use std::sync::atomic::{AtomicU64, Ordering};

use iced::Task;
use iced::futures::SinkExt;
use rustman_core::batch::Batch;
use rustman_core::domain::collection::{Collection, SavedRequest};
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::group::Group;
use rustman_core::domain::model::Scripts;
use rustman_core::domain::response::HttpResponse;
use rustman_core::flow::{Flow, FlowEvent, NodeResult};
use rustman_core::run::{Runner, SendOptions};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::app::update::runner::keep_changes;
use crate::message::{FlowMsg, FlowRunMsg, Message, RunChanges};
use crate::services::http::ReqwestTransport;
use crate::state::flows::{FlowRun, RunEvent, Step};
use crate::state::protection::{acknowledgement_needed, is_unacknowledged};
use crate::state::runner::BODY_KEPT;

const EVENTS_AT_ONCE: usize = 256;
static RUNS: AtomicU64 = AtomicU64::new(0);

pub(super) fn handle(state: &mut AppState, msg: FlowRunMsg) -> Task<Message> {
    let Some(editor) = &mut state.flow_editor else {
        return Task::none();
    };
    match msg {
        FlowRunMsg::EnvironmentChosen(id) => {
            editor.options.env_id = (!id.is_empty()).then_some(id);
            editor.options.acknowledged_env = None;
        }
        FlowRunMsg::ProtectionAcknowledged => {
            let options = &mut editor.options;
            options.acknowledged_env = match options.acknowledged_env {
                Some(_) => None,
                None => options.env_id.clone(),
            };
        }
        FlowRunMsg::KeepChangesToggled => {
            editor.options.keep_changes = !editor.options.keep_changes;
        }
        FlowRunMsg::Started => return start(state),
        FlowRunMsg::Stopped => {
            editor.run.stopped = editor.run.cancel.take().is_some();
            editor.run.current = None;
        }
        FlowRunMsg::Events { generation, events } => {
            if editor.run.generation == generation {
                for event in events {
                    editor.run.apply(event);
                }
            }
        }
        FlowRunMsg::Finished {
            generation,
            changes,
        } => finish(state, generation, *changes),
    }
    Task::none()
}

struct Job {
    flow: Flow,
    collection: Collection,
    groups: Vec<Group>,
    requests: Vec<SavedRequest>,
    batch: Batch,
    runner: Runner<ReqwestTransport>,
    cancel: CancellationToken,
}

enum Report {
    Event(RunEvent),
    Finished(Box<RunChanges>),
}

fn start(state: &mut AppState) -> Task<Message> {
    let Some(editor) = &state.flow_editor else {
        return Task::none();
    };
    if editor.run.is_running() {
        return Task::none();
    }
    if editor.has_errors() {
        state.status_message = Some("Fix the flow's problems before running it".to_owned());
        return Task::none();
    }
    let env = editor
        .options
        .env_id
        .as_ref()
        .and_then(|id| state.environments.iter().find(|env| &env.id == id));
    if let Some(env) =
        env.filter(|env| is_unacknowledged(env, editor.options.acknowledged_env.as_deref()))
    {
        state.status_message = Some(acknowledgement_needed(&env.name));
        return Task::none();
    }
    let env = env.cloned().unwrap_or_else(AppEnvironment::default);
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
    let Some(flow) = super::shown_flow(state).cloned() else {
        return Task::none();
    };
    let Some(collection) = state
        .collections
        .iter()
        .find(|collection| collection.id == flow.collection_id)
        .cloned()
    else {
        return Task::none();
    };
    let mut batch = Batch::new(env);
    batch.fetch = rustman_http::TransportFetch::handle(client.clone());
    batch.contracts.clone_from(&state.contracts);
    batch.globals.clone_from(&state.globals);
    batch.global_scripts = Scripts {
        pre_request: state.global_pre_request_editor.content(),
        test: state.global_test_editor.content(),
    };
    let cancel = CancellationToken::new();
    let options = SendOptions {
        timeout: state.request_timeout(),
        ..SendOptions::default()
    };
    let job = Job {
        groups: state.groups.clone(),
        requests: state
            .requests
            .get(&flow.collection_id)
            .cloned()
            .unwrap_or_default(),
        flow,
        collection,
        batch,
        runner: Runner::new(transport, options),
        cancel: cancel.clone(),
    };
    let generation = RUNS.fetch_add(1, Ordering::Relaxed) + 1;
    if let Some(editor) = &mut state.flow_editor {
        editor.run = FlowRun::started(generation, cancel.drop_guard());
    }
    let stream = iced::stream::channel(
        16,
        async move |mut out: iced::futures::channel::mpsc::Sender<FlowRunMsg>| {
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let worker = tokio::task::spawn_blocking(move || work(job, &sender));
            let mut reports = Vec::new();
            while receiver.recv_many(&mut reports, EVENTS_AT_ONCE).await > 0 {
                for msg in messages(generation, reports.drain(..)) {
                    if out.send(msg).await.is_err() {
                        return;
                    }
                }
            }
            let _ = worker.await;
        },
    );
    Task::run(stream, |msg| Message::Flows(FlowMsg::Run(msg)))
}

fn messages(generation: u64, reports: impl Iterator<Item = Report>) -> Vec<FlowRunMsg> {
    let mut events = Vec::new();
    let mut finished = None;
    for report in reports {
        match report {
            Report::Event(event) => events.push(event),
            Report::Finished(changes) => {
                finished = Some(FlowRunMsg::Finished {
                    generation,
                    changes,
                });
            }
        }
    }
    let events = (!events.is_empty()).then_some(FlowRunMsg::Events { generation, events });
    events.into_iter().chain(finished).collect()
}

fn work(mut job: Job, out: &UnboundedSender<Report>) {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(async {
            let host = crate::app::scripting::Engine;
            tokio::select! {
                biased;
                () = job.cancel.cancelled() => {}
                _ = rustman_core::flow::run(
                    &job.flow,
                    &mut job.batch,
                    &job.runner,
                    &host,
                    &job.collection,
                    &job.groups,
                    &job.requests,
                    tokio::time::sleep,
                    |event| {
                        let _ = out.send(Report::Event(reported(event)));
                    },
                ) => {}
            }
        }),
        Err(e) => eprintln!("rustman: the flow couldn't start: {e}"),
    }
    let _ = out.send(Report::Finished(Box::new(RunChanges {
        collection_vars: job.batch.collection_vars.remove(&job.collection.id),
        env: job.batch.env,
        globals: job.batch.globals,
        note: None,
        recorded: Vec::new(),
    })));
}

fn reported(event: FlowEvent) -> RunEvent {
    match event {
        FlowEvent::NodeStarted(node) => RunEvent::Started(node),
        FlowEvent::NodeFinished {
            node,
            mut result,
            port,
            changed,
        } => {
            let body_cut = match &mut result {
                NodeResult::Request(sent) => sent.response.as_mut().is_some_and(cut_body),
                _ => false,
            };
            RunEvent::Finished(Box::new(Step {
                node,
                result,
                port,
                changed,
                body_cut,
            }))
        }
        FlowEvent::Done(summary) => RunEvent::Ended(summary),
    }
}

/// Keeps the start of a body, as much as is shown.
fn cut_body(response: &mut HttpResponse) -> bool {
    response.binary_data = None;
    let kept = rustman_core::text::head_capped(&response.body, BODY_KEPT).len();
    let is_cut = kept < response.body.len();
    if is_cut {
        response.body.truncate(kept);
        response.body.shrink_to_fit();
    }
    is_cut
}

fn finish(state: &mut AppState, generation: u64, changes: RunChanges) {
    let Some(editor) = &mut state.flow_editor else {
        return;
    };
    if editor.run.generation != generation {
        return;
    }
    editor.run.cancel = None;
    editor.run.current = None;
    if !editor.options.keep_changes {
        return;
    }
    let Some(collection_id) = super::shown_flow(state).map(|flow| flow.collection_id.clone())
    else {
        return;
    };
    let writes = keep_changes(state, &collection_id, changes);
    if !writes.is_empty() {
        state.sidebar.sync_env_rows(&state.environments);
        state.write(writes);
    }
}
