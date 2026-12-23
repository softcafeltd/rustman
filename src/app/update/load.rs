use iced::Task;
use iced::futures::SinkExt;
use rustman_core::batch::Batch;
use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::model::Scripts;
use rustman_core::load::{KEPT_LOAD_RUNS, LoadEvent, LoadPlan, StoredLoadRun};
use rustman_core::run::{Runner, SendOptions};
use rustman_core::store::{Change, StoreError};
use tokio_util::sync::CancellationToken;

use super::runner::{collection_of_group, find_group, requests_in};
use crate::app::AppState;
use crate::message::{LoadMsg, Message, ReportFormat};
use crate::services::http::ReqwestTransport;
use crate::state::load::{LoadForm, LoadPhase, LoadState};
use crate::state::protection::{acknowledgement_needed, is_unacknowledged};
use crate::state::sidebar::AuthTarget;

const WORKER_THREADS: usize = 4;

pub(super) fn handle(state: &mut AppState, msg: LoadMsg) -> Task<Message> {
    match msg {
        LoadMsg::Opened(target) => {
            if let Some(collection_id) = open(state, target) {
                return load_past_runs(state, collection_id);
            }
        }
        LoadMsg::OpenedRequest(request_id) => {
            if let Some(collection_id) = open_request(state, &request_id) {
                return load_past_runs(state, collection_id);
            }
        }
        LoadMsg::OpenedCurrentTab => {
            let saved = state.tabs.active_tab().saved_as.clone();
            let Some((_, request_id)) = saved else {
                state.status_message = Some("Save the request first to load test it".to_owned());
                return Task::none();
            };
            if let Some(collection_id) = open_request(state, &request_id) {
                return load_past_runs(state, collection_id);
            }
        }
        LoadMsg::Closed => {
            if let Some(load) = state.load.take()
                && let Some(cancel) = load.cancel
            {
                cancel.cancel();
            }
        }
        LoadMsg::Started => return start(state),
        LoadMsg::Stopped => {
            if let Some(cancel) = state.load.as_ref().and_then(|l| l.cancel.as_ref()) {
                cancel.cancel();
            }
        }
        LoadMsg::ProfileChosen(kind) => edit(state, |form| form.kind = kind),
        LoadMsg::UsersChanged(text) => edit(state, |form| form.vus = text),
        LoadMsg::DurationChanged(text) => edit(state, |form| form.duration = text),
        LoadMsg::StagesChanged(text) => edit(state, |form| form.stages = text),
        LoadMsg::RateChanged(text) => edit(state, |form| form.rps = text),
        LoadMsg::MaxUsersChanged(text) => edit(state, |form| form.max_vus = text),
        LoadMsg::ThinkChanged(text) => edit(state, |form| form.think = text),
        LoadMsg::ScriptsToggled => edit(state, |form| form.scripts = !form.scripts),
        LoadMsg::EnvironmentChosen(id) => edit(state, |form| {
            form.env_id = (!id.is_empty()).then_some(id);
            form.acknowledged_env = None;
        }),
        LoadMsg::ProtectionAcknowledged => edit(state, |form| {
            form.acknowledged_env = match form.acknowledged_env {
                Some(_) => None,
                None => form.env_id.clone(),
            }
        }),
        LoadMsg::ThresholdsChanged(text) => edit(state, |form| form.thresholds = text),
        LoadMsg::Event { generation, event } => on_event(state, generation, event),
        LoadMsg::PastRunsLoaded {
            collection_id,
            runs,
        } => match runs {
            Ok(runs) => {
                if let Some(load) = state
                    .load
                    .as_mut()
                    .filter(|l| l.collection_id == collection_id)
                {
                    load.past_runs = runs;
                }
            }
            Err(e) => {
                state.status_message = Some(format!("Couldn't read the saved load runs: {e}"))
            }
        },
        LoadMsg::PastRunOpened(id) => {
            if state.load.as_ref().is_some_and(|l| !l.is_running()) {
                return read_past_run(state, id);
            }
        }
        LoadMsg::PastRunLoaded(Ok(Some(run))) => show_past_run(state, *run),
        LoadMsg::PastRunLoaded(Ok(None)) => {
            state.status_message = Some("That load run is no longer saved".to_owned())
        }
        LoadMsg::PastRunLoaded(Err(e)) => {
            state.status_message = Some(format!("Couldn't read that load run: {e}"))
        }
        LoadMsg::CompareChosen(id) => {
            if let Some(load) = state.load.as_mut() {
                load.compare = load.past_runs.iter().find(|run| run.id == id).cloned();
            }
        }
        LoadMsg::CompareCleared => {
            if let Some(load) = state.load.as_mut() {
                load.compare = None;
            }
        }
        LoadMsg::ExportRequested(format) => return export(state, format),
        LoadMsg::Exported(Ok(path)) => {
            state.status_message = Some(format!("Saved the report to {path}"))
        }
        LoadMsg::Exported(Err(e)) => {
            state.status_message = Some(format!("Couldn't save the report: {e}"))
        }
    }
    Task::none()
}

fn edit(state: &mut AppState, change: impl FnOnce(&mut LoadForm)) {
    if let Some(load) = state.load.as_mut().filter(|l| !l.is_running()) {
        change(&mut load.form);
        load.error = None;
    }
}

fn open(state: &mut AppState, target: AuthTarget) -> Option<String> {
    state.sidebar.context_menu = None;
    let (collection_id, group_id) = match target {
        AuthTarget::Collection(id) => (id, None),
        AuthTarget::Group(id) => (collection_of_group(&state.groups, &id)?, Some(id)),
    };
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
    let requests = requests.into_iter().cloned().collect();
    install(state, collection_id.clone(), title, requests);
    Some(collection_id)
}

fn open_request(state: &mut AppState, request_id: &str) -> Option<String> {
    state.sidebar.context_menu = None;
    let (collection_id, request) =
        state
            .requests
            .iter()
            .find_map(|(collection_id, requests)| {
                requests
                    .iter()
                    .find(|r| r.id == request_id)
                    .map(|r| (collection_id.clone(), r.clone()))
            })?;
    let collection = state.collections.iter().find(|c| c.id == collection_id)?;
    let title = format!("{} / {}", collection.name, request.name);
    install(state, collection_id.clone(), title, vec![request]);
    Some(collection_id)
}

fn install(
    state: &mut AppState,
    collection_id: String,
    title: String,
    requests: Vec<SavedRequest>,
) {
    if let Some(previous) = state.load.take()
        && let Some(cancel) = previous.cancel
    {
        cancel.cancel();
    }
    let form = LoadForm {
        env_id: state.active_env().map(|e| e.id.clone()),
        ..LoadForm::default()
    };
    state.load = Some(LoadState {
        collection_id,
        title,
        requests,
        form,
        phase: LoadPhase::Ready,
        generation: 0,
        cancel: None,
        started_at: 0,
        setup: None,
        series: Vec::new(),
        summary: None,
        error: None,
        past_runs: Vec::new(),
        compare: None,
    });
}

fn plan_from_form(state: &AppState) -> Result<LoadPlan, String> {
    let load = state
        .load
        .as_ref()
        .ok_or_else(|| "The load test is closed".to_owned())?;
    let profile = load.form.profile()?;
    let think_time = load.form.think_time()?;
    let thresholds = load.form.threshold_list()?;
    let collection = state
        .collections
        .iter()
        .find(|c| c.id == load.collection_id)
        .cloned()
        .ok_or_else(|| "The collection was deleted".to_owned())?;
    let saved = state
        .requests
        .get(&collection.id)
        .map_or(&[][..], Vec::as_slice);
    let requests: Vec<SavedRequest> = load
        .requests
        .iter()
        .filter_map(|r| saved.iter().find(|s| s.id == r.id).cloned())
        .collect();
    if requests.is_empty() {
        return Err("There is no request to run".to_owned());
    }
    let env = load
        .form
        .env_id
        .as_ref()
        .and_then(|id| state.environments.iter().find(|e| &e.id == id))
        .cloned()
        .unwrap_or_default();
    if is_unacknowledged(&env, load.form.acknowledged_env.as_deref()) {
        return Err(acknowledgement_needed(&env.name));
    }
    Ok(LoadPlan {
        collection,
        groups: state.groups.clone(),
        requests,
        profile,
        think_time,
        scripts: load.form.scripts,
        env,
        thresholds,
    })
}

fn start(state: &mut AppState) -> Task<Message> {
    if state.load.as_ref().is_none_or(LoadState::is_running) {
        return Task::none();
    }
    let plan = match plan_from_form(state) {
        Ok(plan) => plan,
        Err(message) => {
            if let Some(load) = state.load.as_mut() {
                load.error = Some(message);
            }
            return Task::none();
        }
    };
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
    let mut batch = Batch::new(plan.env.clone());
    batch.fetch = rustman_http::TransportFetch::handle(client.clone());
    batch.contracts.clone_from(&state.contracts);
    batch.globals = state.globals.clone();
    batch.global_scripts = Scripts {
        pre_request: state.global_pre_request_editor.content(),
        test: state.global_test_editor.content(),
    };
    let runner = Runner::new(
        transport,
        SendOptions {
            timeout,
            ..SendOptions::default()
        },
    );
    let Some(load) = state.load.as_mut() else {
        return Task::none();
    };
    load.generation += 1;
    load.started_at = rustman_core::time::now_millis();
    load.phase = LoadPhase::Running;
    load.error = None;
    load.series.clear();
    load.summary = None;
    load.setup = Some(plan.setup());
    let generation = load.generation;
    let cancel = CancellationToken::new();
    load.cancel = Some(cancel.clone());

    let stream = iced::stream::channel(
        64,
        async move |mut out: iced::futures::channel::mpsc::Sender<LoadMsg>| {
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let worker =
                tokio::task::spawn_blocking(move || work(plan, batch, runner, cancel, sender));
            while let Some(event) = receiver.recv().await {
                if out
                    .send(LoadMsg::Event { generation, event })
                    .await
                    .is_err()
                {
                    break;
                }
            }
            let _ = worker.await;
        },
    );
    Task::run(stream, Message::Load)
}

fn work(
    plan: LoadPlan,
    batch: Batch,
    runner: Runner<ReqwestTransport>,
    cancel: CancellationToken,
    events: tokio::sync::mpsc::UnboundedSender<LoadEvent>,
) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .enable_all()
        .build();
    match runtime {
        Ok(runtime) => {
            let _ = runtime.block_on(rustman_load::run(
                plan,
                batch,
                runner,
                crate::app::scripting::Engine,
                cancel,
                events,
            ));
        }
        Err(e) => {
            let _ = events.send(LoadEvent::Failed(format!(
                "The load test couldn't start: {e}"
            )));
        }
    }
}

fn on_event(state: &mut AppState, generation: u64, event: LoadEvent) {
    let Some(load) = state.load.as_mut().filter(|l| l.generation == generation) else {
        return;
    };
    match event {
        LoadEvent::Tick(stats) => load.series.push(stats),
        LoadEvent::Failed(message) => {
            load.phase = LoadPhase::Ready;
            load.cancel = None;
            load.error = Some(message);
        }
        LoadEvent::Done(summary) => {
            load.phase = LoadPhase::Finished;
            load.cancel = None;
            let Some(setup) = load.setup.clone() else {
                return;
            };
            let run = StoredLoadRun::new(
                load.collection_id.clone(),
                load.started_at,
                setup,
                summary.clone(),
            );
            let mut listed = run.clone();
            listed.summary.series.clear();
            load.past_runs.insert(0, listed);
            load.past_runs.truncate(KEPT_LOAD_RUNS);
            load.series.clone_from(&summary.series);
            load.summary = Some(summary);
            state.write(vec![Change::PutLoadRun(Box::new(run))]);
        }
    }
}

fn load_past_runs(state: &AppState, collection_id: String) -> Task<Message> {
    let Some(store) = state.store.as_ref() else {
        return Task::none();
    };
    let wanted = collection_id.clone();
    let read = store.read(move |store| {
        rustman_store::list_load_runs(store.connection(), &wanted).map_err(StoreError::new)
    });
    Task::perform(read, move |runs| {
        Message::Load(LoadMsg::PastRunsLoaded {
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
        rustman_store::get_load_run(store.connection(), &id)
            .map(|run| run.map(Box::new))
            .map_err(StoreError::new)
    });
    Task::perform(read, |run| Message::Load(LoadMsg::PastRunLoaded(run)))
}

fn show_past_run(state: &mut AppState, run: StoredLoadRun) {
    let Some(load) = state
        .load
        .as_mut()
        .filter(|l| !l.is_running() && l.collection_id == run.collection_id)
    else {
        return;
    };
    load.series.clone_from(&run.summary.series);
    load.started_at = run.started_at;
    load.setup = Some(run.setup);
    load.summary = Some(run.summary);
    load.phase = LoadPhase::Finished;
    load.error = None;
}

fn render_report(state: &AppState, format: ReportFormat) -> Option<String> {
    let load = state.load.as_ref()?;
    let summary = load.summary.as_ref()?;
    match format {
        ReportFormat::Json => serde_json::to_string_pretty(summary).ok(),
        ReportFormat::Html => Some(rustman_formats::report::load_html(
            &format!("Load test of {}", load.title),
            summary,
        )),
        ReportFormat::Junit | ReportFormat::Har => None,
    }
}

fn export(state: &AppState, format: ReportFormat) -> Task<Message> {
    let (Some(load), Some(report)) = (state.load.as_ref(), render_report(state, format)) else {
        return Task::none();
    };
    let file_name = format!(
        "load-{}.{}",
        load.title.replace(['/', '\\'], "-"),
        format.extension()
    );
    let extension = format.extension();
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .add_filter(format.filter_name(), &[extension])
                .set_file_name(file_name)
                .set_title("Save the load test's report")
                .save_file()
                .await?;
            Some(
                std::fs::write(file.path(), report)
                    .map(|()| file.path().display().to_string())
                    .map_err(|e| e.to_string()),
            )
        },
        |saved| match saved {
            Some(result) => Message::Load(LoadMsg::Exported(result)),
            None => Message::App(crate::message::AppMsg::Noop),
        },
    )
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::thread;
    use std::time::Duration;

    use iced::{Event, Point, mouse};
    use rustman_core::domain::collection::Collection;
    use rustman_core::domain::environment::AppEnvironment;
    use rustman_core::load::{LatencyStats, LoadSummary, RequestSummary, SecondStats};

    use super::*;
    use crate::state::load::ProfileKind;
    use crate::test_support::{TempDir, complete};
    use crate::test_window::TestWindow;

    fn serve_until_told(stop: Arc<AtomicBool>, hits: Arc<AtomicU64>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let Ok((mut stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                };
                let hits = hits.clone();
                thread::spawn(move || {
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    let mut seen = Vec::new();
                    let mut chunk = [0_u8; 1024];
                    while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => seen.extend_from_slice(&chunk[..n]),
                        }
                    }
                    hits.fetch_add(1, Ordering::SeqCst);
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                });
            }
        });
        base
    }

    fn state_with(base: &str) -> (AppState, TempDir, String) {
        let dir = TempDir::new("load");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "Local".into(),
            variables: [("base".to_owned(), base.to_owned())].into(),
            is_active: true,
            ..Default::default()
        }];
        let collection = Collection::new("Shop".into());
        let id = collection.id.clone();
        let mut request = SavedRequest::new_in(id.clone(), "List".into());
        request.url = "{{base}}/items".into();
        state.requests.insert(id.clone(), vec![request]);
        state.write(vec![Change::PutCollection(collection.clone())]);
        state.collections.push(collection);
        (state, dir, id)
    }

    fn send(state: &mut AppState, msg: LoadMsg) {
        let task = crate::app::update::update(state, Message::Load(msg));
        complete(state, task);
    }

    fn load(state: &AppState) -> &LoadState {
        state.load.as_ref().unwrap()
    }

    fn done_event(requests: u64) -> LoadEvent {
        LoadEvent::Done(LoadSummary {
            requests,
            series: vec![SecondStats {
                second: 1,
                requests,
                ..SecondStats::default()
            }],
            ..LoadSummary::default()
        })
    }

    #[test]
    fn opening_lists_the_requests_and_starts_on_the_active_environment() {
        let (mut state, _dir, id) = state_with("http://x.test");
        send(&mut state, LoadMsg::Opened(AuthTarget::Collection(id)));
        let open = load(&state);
        assert_eq!((open.title.as_str(), open.requests.len()), ("Shop", 1));
        assert_eq!(open.form.env_id.as_deref(), Some("env"));
        assert_eq!(open.phase, LoadPhase::Ready);
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, LoadMsg::Closed);
        assert!(state.load.is_none());
    }

    #[test]
    fn the_open_tab_is_load_tested_only_once_it_is_saved_and_one_request_opens_alone() {
        let (mut state, _dir, id) = state_with("http://x.test");
        send(&mut state, LoadMsg::OpenedCurrentTab);
        assert!(state.load.is_none());
        assert!(
            state
                .status_message
                .as_deref()
                .unwrap()
                .contains("Save the request first")
        );

        let request_id = state.requests[&id][0].id.clone();
        state.tabs.active_tab_mut().saved_as = Some((id, request_id));
        send(&mut state, LoadMsg::OpenedCurrentTab);
        let open = load(&state);
        assert_eq!(
            (open.title.as_str(), open.requests.len()),
            ("Shop / List", 1)
        );
    }

    #[test]
    fn a_protected_environment_blocks_a_load_test_until_it_is_acknowledged() {
        let (mut state, _dir, id) = state_with("http://x.test");
        state.environments[0].protected = true;
        send(&mut state, LoadMsg::Opened(AuthTarget::Collection(id)));
        send(&mut state, LoadMsg::Started);
        assert_eq!(load(&state).phase, LoadPhase::Ready);
        assert!(load(&state).error.as_deref().unwrap().contains("protected"));
        std::hint::black_box(crate::ui::layout::view(&state));

        send(&mut state, LoadMsg::ProtectionAcknowledged);
        assert!(super::plan_from_form(&state).is_ok());
        send(&mut state, LoadMsg::EnvironmentChosen("env".into()));
        assert!(super::plan_from_form(&state).is_err());
    }

    fn finished_run(requests: u64) -> LoadSummary {
        let mut series: Vec<SecondStats> = (1..=30)
            .map(|second| SecondStats {
                second,
                vus: 10,
                requests: 30 + second % 4,
                errors: u64::from(second == 12),
                p95_us: if second == 1 {
                    16_400_000
                } else {
                    300_000 + 1_000 * (second * 7 % 23)
                },
                ..SecondStats::default()
            })
            .collect();
        series.push(SecondStats {
            second: 30,
            requests: 3,
            p95_us: 305_000,
            ..SecondStats::default()
        });
        let latency = LatencyStats {
            p50_us: 301_100,
            p95_us: 329_730,
            p99_us: 1_240_000,
            ..LatencyStats::default()
        };
        let mut summary = LoadSummary {
            duration_ms: 30_212,
            requests,
            errors: 1,
            error_rate: 0.001,
            rps: requests as f64 / 30.2,
            latency,
            per_request: ["List orders", "Create an order"]
                .map(|name| RequestSummary {
                    name: name.to_owned(),
                    requests: requests / 2,
                    errors: 0,
                    latency,
                })
                .to_vec(),
            series,
            ..LoadSummary::default()
        };
        summary.evaluate(&LoadForm::default().threshold_list().unwrap());
        summary
    }

    fn finish(state: &mut AppState, requests: u64) {
        let setup = super::plan_from_form(state).unwrap().setup();
        let open = state.load.as_mut().unwrap();
        open.setup = Some(setup);
        open.started_at += 90_000_000;
        open.phase = LoadPhase::Running;
        let generation = open.generation;
        send(
            state,
            LoadMsg::Event {
                generation,
                event: LoadEvent::Done(finished_run(requests)),
            },
        );
    }

    fn click(state: &AppState, at: Point) -> Vec<Message> {
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        TestWindow::new().input(state, at, &[press, release])
    }

    #[test]
    fn the_run_button_starts_a_run_only_while_the_fields_are_right() {
        let (mut state, _dir, id) = state_with("http://x.test");
        send(&mut state, LoadMsg::Opened(AuthTarget::Collection(id)));
        let button = TestWindow::new()
            .bounds_of(&state, crate::ui::load::RUN_ID)
            .unwrap()
            .center();
        let starts = |messages: Vec<Message>| {
            messages
                .iter()
                .any(|m| matches!(m, Message::Load(LoadMsg::Started)))
        };
        assert!(starts(click(&state, button)));
        send(&mut state, LoadMsg::UsersChanged("lots".into()));
        assert!(!starts(click(&state, button)));
    }

    #[test]
    fn editing_a_field_clears_the_last_error() {
        let (mut state, _dir, id) = state_with("http://x.test");
        send(&mut state, LoadMsg::Opened(AuthTarget::Collection(id)));
        send(&mut state, LoadMsg::UsersChanged("lots".into()));
        send(&mut state, LoadMsg::Started);
        assert!(load(&state).error.is_some());
        send(&mut state, LoadMsg::UsersChanged("5".into()));
        assert!(load(&state).error.is_none());
    }

    #[test]
    fn every_state_of_the_screen_is_drawn() {
        for theme in [
            crate::ui::theme::APPLE_LIGHT,
            crate::ui::theme::APPLE_DARK,
            0,
        ] {
            let (mut state, _dir, id) = state_with("http://x.test");
            state.theme_idx = theme;
            let shot = |state: &AppState, name: &str| {
                TestWindow::new().save(state, &format!("load_{theme}_{name}"));
            };
            send(&mut state, LoadMsg::Opened(AuthTarget::Collection(id)));
            shot(&state, "ready");
            send(&mut state, LoadMsg::ProfileChosen(ProfileKind::Ramp));
            finish(&mut state, 1210);
            send(&mut state, LoadMsg::ProfileChosen(ProfileKind::Rate));
            send(&mut state, LoadMsg::UsersChanged("10".into()));
            finish(&mut state, 940);
            let older = load(&state).past_runs[1].id.clone();
            shot(&state, "finished");
            send(&mut state, LoadMsg::CompareChosen(older));
            shot(&state, "compared");
            TestWindow::sized(iced::Size::new(800.0, 600.0))
                .save(&state, &format!("load_{theme}_narrow"));
            let open = state.load.as_mut().unwrap();
            open.phase = LoadPhase::Running;
            open.series.truncate(12);
            shot(&state, "running");
            std::hint::black_box(crate::ui::layout::view(&state));
        }
    }

    #[test]
    fn a_bad_field_is_reported_and_nothing_starts() {
        let (mut state, _dir, id) = state_with("http://x.test");
        send(&mut state, LoadMsg::Opened(AuthTarget::Collection(id)));
        send(&mut state, LoadMsg::UsersChanged("lots".into()));
        send(&mut state, LoadMsg::Started);
        let open = load(&state);
        assert_eq!(open.phase, LoadPhase::Ready);
        assert!(open.error.as_deref().unwrap().contains("Users"));
        send(&mut state, LoadMsg::UsersChanged("99999".into()));
        send(&mut state, LoadMsg::Started);
        assert!(load(&state).error.as_deref().unwrap().contains("2000"));
    }

    #[test]
    fn events_of_a_replaced_run_are_dropped_and_ticks_and_the_end_are_kept() {
        let (mut state, _dir, id) = state_with("http://x.test");
        send(
            &mut state,
            LoadMsg::Opened(AuthTarget::Collection(id.clone())),
        );
        state.load.as_mut().unwrap().generation = 2;
        state.load.as_mut().unwrap().phase = LoadPhase::Running;
        state.load.as_mut().unwrap().setup = Some(
            load(&state)
                .form
                .profile()
                .map(|profile| rustman_core::load::LoadSetup {
                    profile,
                    think_time_ms: 0,
                    scripts: false,
                    env_id: String::new(),
                    request_ids: Vec::new(),
                    thresholds: Vec::new(),
                })
                .unwrap(),
        );

        send(
            &mut state,
            LoadMsg::Event {
                generation: 1,
                event: LoadEvent::Tick(SecondStats::default()),
            },
        );
        assert!(load(&state).series.is_empty(), "a stale tick is dropped");
        send(
            &mut state,
            LoadMsg::Event {
                generation: 2,
                event: LoadEvent::Tick(SecondStats {
                    second: 1,
                    ..SecondStats::default()
                }),
            },
        );
        assert_eq!(load(&state).series.len(), 1);

        send(
            &mut state,
            LoadMsg::Event {
                generation: 2,
                event: done_event(7),
            },
        );
        let finished = load(&state);
        assert_eq!(finished.phase, LoadPhase::Finished);
        assert_eq!(finished.summary.as_ref().unwrap().requests, 7);
        assert_eq!(finished.past_runs.len(), 1);

        let stored = rustman_store::list_load_runs(&state.db(), &id).unwrap();
        assert_eq!(stored.len(), 1);
        let whole = rustman_store::get_load_run(&state.db(), &stored[0].id)
            .unwrap()
            .unwrap();
        assert_eq!(
            whole.summary.series.len(),
            1,
            "the series is kept with the run"
        );
        std::hint::black_box(crate::ui::layout::view(&state));
    }

    #[test]
    fn a_failure_returns_to_ready_with_the_reason_and_a_saved_run_can_be_opened_and_compared() {
        let (mut state, _dir, id) = state_with("http://x.test");
        send(
            &mut state,
            LoadMsg::Opened(AuthTarget::Collection(id.clone())),
        );
        state.load.as_mut().unwrap().phase = LoadPhase::Running;
        send(
            &mut state,
            LoadMsg::Event {
                generation: 0,
                event: LoadEvent::Failed("no luck".into()),
            },
        );
        let failed = load(&state);
        assert_eq!(
            (failed.phase, failed.error.as_deref()),
            (LoadPhase::Ready, Some("no luck"))
        );

        let setup = rustman_core::load::LoadSetup {
            profile: failed.form.profile().unwrap(),
            think_time_ms: 0,
            scripts: false,
            env_id: String::new(),
            request_ids: Vec::new(),
            thresholds: Vec::new(),
        };
        let run = StoredLoadRun::new(
            id.clone(),
            5,
            setup,
            LoadSummary {
                requests: 9,
                ..LoadSummary::default()
            },
        );
        let run_id = run.id.clone();
        state.write(vec![Change::PutLoadRun(Box::new(run))]);
        let listed = rustman_store::list_load_runs(&state.db(), &id).unwrap();
        send(
            &mut state,
            LoadMsg::PastRunsLoaded {
                collection_id: id.clone(),
                runs: Ok(listed),
            },
        );
        send(&mut state, LoadMsg::PastRunOpened(run_id.clone()));
        assert_eq!(load(&state).summary.as_ref().unwrap().requests, 9);
        assert_eq!(load(&state).phase, LoadPhase::Finished);

        send(&mut state, LoadMsg::CompareChosen(run_id));
        assert!(load(&state).compare.is_some());
        std::hint::black_box(crate::ui::layout::view(&state));
        send(&mut state, LoadMsg::CompareCleared);
        assert!(load(&state).compare.is_none());
    }

    #[test]
    fn a_short_run_against_a_local_server_finishes_saves_and_never_touches_history() {
        let stop = Arc::new(AtomicBool::new(false));
        let hits = Arc::new(AtomicU64::new(0));
        let base = serve_until_told(stop.clone(), hits.clone());
        let (mut state, _dir, id) = state_with(&base);
        send(
            &mut state,
            LoadMsg::Opened(AuthTarget::Collection(id.clone())),
        );
        send(&mut state, LoadMsg::UsersChanged("2".into()));
        send(&mut state, LoadMsg::DurationChanged("1s".into()));
        send(
            &mut state,
            LoadMsg::ThresholdsChanged("error_rate<1%".into()),
        );
        assert_eq!(load(&state).form.kind, ProfileKind::Constant);

        send(&mut state, LoadMsg::Started);

        stop.store(true, Ordering::SeqCst);
        let finished = load(&state);
        assert_eq!(finished.phase, LoadPhase::Finished, "{:?}", finished.error);
        let summary = finished.summary.as_ref().unwrap();
        assert!(
            summary.requests > 0 && summary.requests == hits.load(Ordering::SeqCst),
            "{summary:?}"
        );
        assert_eq!(summary.errors, 0);
        assert!(summary.passed());
        assert_eq!(
            rustman_store::list_load_runs(&state.db(), &id)
                .unwrap()
                .len(),
            1
        );
        assert!(rustman_store::get_history(&state.db()).unwrap().is_empty());
    }
}
