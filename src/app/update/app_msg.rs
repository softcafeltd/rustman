use iced::Task;
use rustman_core::script::run_tests;
use rustman_core::store::HistoryStore;

use crate::app::AppState;
use crate::app::scripting::{Engine, apply_env_changes};
use crate::app::session::{AUTOSAVE_PAUSE, persist_session, save_before_exit};
use crate::domain::collection::SavedRequest;
use crate::domain::history::HistoryEntry;
use crate::domain::response::{BinaryPreviewKind, HttpResponse};
use crate::jobs::JobKind;
use crate::message::{AppMsg, FlowMsg, FormatTarget, Message};
use crate::services::http::HttpResult;
use crate::state::message_log::LogPhase;
use crate::state::tabs::TestResult;

/// Largest binary response, in bytes, we will try to render a rich preview for.
///
/// The spreadsheet path decodes the entire document in one go, so an oversized
/// download would tie up a blocking worker and can exhaust memory. Past this
/// the UI shows the plain "too large to preview" note instead.
const PREVIEW_BYTE_LIMIT: usize = 32 * 1024 * 1024;

/// What a response shows besides its raw body.
enum Preview {
    /// Text, laid out for the viewer off the UI thread.
    Text,
    /// A spreadsheet small enough to parse for a preview.
    Spreadsheet,
    /// Binary with no preview: an image, a PDF, an archive, or a spreadsheet
    /// past [`PREVIEW_BYTE_LIMIT`].
    Nothing,
}

impl Preview {
    fn of(resp: &HttpResponse) -> Self {
        if !resp.is_binary {
            Preview::Text
        } else if matches!(resp.binary_preview_kind(), BinaryPreviewKind::Spreadsheet)
            && resp.body_size <= PREVIEW_BYTE_LIMIT
        {
            Preview::Spreadsheet
        } else {
            Preview::Nothing
        }
    }
}

/// Moves the keyboard focus into the active tab's URL bar. The operation
/// runs on the next view, so it finds a tab opened in the same update.
pub(super) fn focus_url_bar(state: &mut AppState) -> Task<Message> {
    state.tabs.reveal_active();
    // Code editors keep their own focus flag (they take no part in iced's
    // focus operations) and only drop it on an outside click. Moving focus
    // by keyboard must blur them explicitly, or the body editor keeps
    // receiving keystrokes alongside the URL bar.
    let tab = state.tabs.active_tab_mut();
    tab.body_editor.lose_focus();
    tab.graphql_variables_editor.lose_focus();
    tab.pre_request_editor.lose_focus();
    tab.test_editor.lose_focus();
    tab.response_editor.lose_focus();
    iced::widget::operation::focus(crate::ui::request::url_bar::URL_EDITOR_ID)
}

pub(super) fn show_response(state: &mut AppState, response: HttpResponse) -> Task<Message> {
    let timeout_ms = u64::try_from(state.request_timeout().as_millis()).unwrap_or(u64::MAX);
    let tab = state.tabs.active_tab_mut();
    let tab_id = tab.id.clone();
    tab.test_results.clear();
    tab.viewer_processing = true;
    tab.active_response_tab = crate::message::ResponseTab::Body;
    let preview = Preview::of(&response);
    tab.set_response(response, timeout_ms);
    start_viewer(tab, tab_id, preview)
}

/// Whether the process may end at once once the session is saved: no git
/// job is writing a working tree.
fn nothing_left_to_write(state: &AppState) -> bool {
    !state.git.jobs.is_busy()
}

fn save_env_and_collection(
    state: &mut AppState,
    collection_id: Option<&str>,
    env: Option<crate::domain::environment::AppEnvironment>,
    scripts: &rustman_core::script::ScriptsOutcome,
) {
    apply_env_changes(state, env, scripts);
    crate::app::scripting::save_collection_changes(state, collection_id, scripts);
    crate::app::scripting::save_global_changes(state, scripts);
}

fn run_tests_task(
    generation: u64,
    tab_id: String,
    collection_id: Option<String>,
    chain: rustman_core::script::ScriptChain,
    request: crate::domain::model::Request,
    response: HttpResponse,
    env: Option<crate::domain::environment::AppEnvironment>,
) -> Task<Message> {
    Task::perform(
        async move {
            let ran = tokio::task::spawn_blocking(move || {
                let mut env = env;
                let scripts = run_tests(&Engine, &chain, &request, &response, env.as_mut());
                (env, scripts)
            })
            .await;
            match ran {
                Ok((env, scripts)) => AppMsg::TestsDone {
                    generation,
                    tab_id,
                    collection_id,
                    env,
                    scripts,
                },
                Err(_) => AppMsg::Noop,
            }
        },
        Message::App,
    )
}

/// Lays out what the tab's response shows besides its raw body, off the UI
/// thread.
fn start_viewer(
    t: &mut crate::state::tabs::RequestTabState,
    tab_id: String,
    preview: Preview,
) -> Task<Message> {
    let body = match preview {
        Preview::Text => t
            .response
            .as_ref()
            .map(|r| r.body.clone())
            .unwrap_or_default(),
        Preview::Nothing => {
            t.response_preview = crate::state::tabs::ResponsePreview::None;
            t.viewer_processing = false;
            return Task::none();
        }
        Preview::Spreadsheet => {
            t.response_preview = crate::state::tabs::ResponsePreview::None;
            t.viewer_processing = false;
            let Some(bytes) = t.response.as_ref().and_then(|r| r.binary_data.clone()) else {
                return Task::none();
            };
            let (generation, cancel) = t.jobs.start(JobKind::Parse);
            return Task::perform(
                async move {
                    tokio::select! {
                        biased;
                        () = cancel.cancelled() => AppMsg::Noop,
                        parsed = tokio::task::spawn_blocking(move || {
                            crate::services::spreadsheet::parse_first_sheet(&bytes)
                        }) => match parsed {
                            Ok(result) => AppMsg::SpreadsheetPreviewReady { generation, tab_id, result },
                            Err(_) => AppMsg::Noop,
                        },
                    }
                },
                Message::App,
            );
        }
    };
    let (parse_generation, parse_cancel) = t.jobs.start(JobKind::Parse);
    let use_tabs = t.body_indent_tabs;
    Task::perform(
        async move {
            tokio::select! {
                biased;
                () = parse_cancel.cancelled() => AppMsg::Noop,
                built = tokio::task::spawn_blocking(move || {
                    match serde_json::from_str::<serde_json::Value>(&body) {
                        Ok(json) => (rustman_core::text::pretty_value(&json, use_tabs), true),
                        Err(_) => (body, false),
                    }
                }) => match built {
                    Ok((content_text, is_json)) => AppMsg::ViewerReady {
                        generation: parse_generation,
                        tab_id,
                        content_text,
                        is_json,
                    },
                    Err(_) => AppMsg::Noop,
                },
            }
        },
        Message::App,
    )
}

pub(super) fn handle(state: &mut AppState, msg: AppMsg) -> Task<Message> {
    match msg {
        AppMsg::HttpResponse { generation, result } => {
            let HttpResult {
                tab_id,
                env_id,
                request,
                response,
            } = result;
            let timeout_ms = u64::try_from(state.timeout_for(request.timeout_ms).as_millis())
                .unwrap_or(u64::MAX);
            let Some(tab) = state.tabs.get_mut(&tab_id) else {
                return Task::none();
            };
            if !tab.jobs.is_current(JobKind::Request, generation) {
                return Task::none();
            }
            tab.is_loading = false;
            tab.viewer_processing = true;
            if let Some(stream) = &mut tab.stream {
                stream.outbox = None;
                if stream.log.phase == LogPhase::Live {
                    stream.log.phase = LogPhase::Ended;
                }
            }
            let (status, duration_ms) = (response.status, response.duration_ms);
            let preview = Preview::of(&response);
            tab.set_response(response, timeout_ms);

            let chain = state.tabs.tabs.iter().find(|t| t.id == tab_id).map(|t| {
                (
                    state.script_chain(t, rustman_core::script_chain::Listen::Test),
                    t.saved_as.clone(),
                )
            });
            let Some((chain, saved_as)) = chain else {
                return Task::none();
            };
            let env = state
                .environments
                .iter()
                .find(|e| Some(&e.id) == env_id.as_ref())
                .cloned();
            let Some(response) = state
                .tabs
                .tabs
                .iter()
                .find(|t| t.id == tab_id)
                .and_then(|t| t.response.as_ref())
            else {
                return Task::none();
            };
            let source = saved_as.as_ref().map(|(_, request_id)| request_id.clone());
            let has_tests = chain.scripts.iter().any(|s| !s.source.trim().is_empty())
                || !request.scripts.test.trim().is_empty()
                || !request.checks.is_empty();
            let tests = has_tests.then(|| {
                let response = HttpResponse {
                    binary_data: None,
                    ..response.clone()
                };
                let collection_id = saved_as.map(|(collection_id, _)| collection_id);
                run_tests_task(
                    generation,
                    tab_id.clone(),
                    collection_id,
                    chain,
                    request.clone(),
                    response,
                    env,
                )
            });

            // What was sent, under an id of its own: the tab's id would make
            // every entry from one tab reopen that tab.
            let mut sent = SavedRequest::from(request);
            sent.id = uuid::Uuid::new_v4().to_string();
            if !state.history_keeps_secrets {
                rustman_core::history_mask::mask_credentials(&mut sent);
            }
            let mut entry = HistoryEntry::new(
                sent,
                i32::from(status),
                i64::try_from(duration_ms).unwrap_or(i64::MAX),
            );
            entry.source = source;
            state.history.insert(0, entry.summary());
            if let Some(store) = &state.store {
                store.write_with(
                    move |store| store.append_history(entry),
                    |e| Message::App(AppMsg::StoreFailed(e)),
                );
            }
            if state.history.len() > 100 {
                state.history.truncate(100);
            }

            let Some(t) = state.tabs.get_mut(&tab_id) else {
                return Task::none();
            };
            let viewer = start_viewer(t, tab_id, preview);
            return Task::batch(tests.into_iter().chain([viewer]));
        }
        AppMsg::StreamUpdate {
            generation,
            tab_id,
            stop,
            update,
        } => {
            return super::message_log::stream_update(state, generation, &tab_id, stop, update);
        }
        AppMsg::PreRequestDone {
            generation,
            tab_id,
            collection_id,
            request,
            env,
            scripts,
        } => {
            return crate::app::request_ops::finish_pre_request(
                state,
                generation,
                &tab_id,
                collection_id.as_deref(),
                *request,
                env,
                scripts,
            );
        }
        AppMsg::TestsDone {
            generation,
            tab_id,
            collection_id,
            env,
            scripts,
        } => {
            save_env_and_collection(state, collection_id.as_deref(), env, &scripts);
            if let Some(t) = state.tabs.get_mut(&tab_id)
                && t.jobs.is_current(JobKind::Request, generation)
            {
                t.test_results = scripts
                    .tests
                    .into_iter()
                    .map(|test| TestResult {
                        name: test.name,
                        passed: test.passed,
                    })
                    .collect();
                t.script_error = scripts.error;
                t.extend_script_logs(scripts.logs);
            }
        }
        AppMsg::OAuth2TokenFetched {
            generation,
            tab_id,
            result,
        } => {
            if let Some(tab) = state.tabs.get_mut(&tab_id)
                && tab.jobs.is_current(JobKind::Token, generation)
            {
                match result {
                    Ok(token) => {
                        tab.oauth2.access_token = token;
                        tab.modified = true;
                        tab.token_fetch = crate::state::tabs::TokenFetch::Done;
                    }
                    Err(error) => tab.token_fetch = crate::state::tabs::TokenFetch::Failed(error),
                }
            }
        }
        AppMsg::ViewerReady {
            generation,
            tab_id,
            content_text,
            is_json,
        } => {
            if let Some(tab) = state.tabs.get_mut(&tab_id) {
                if tab.jobs.is_current(JobKind::Parse, generation) {
                    tab.set_viewer_content(&content_text, is_json);
                    tab.html_fallback_text = tab
                        .response
                        .as_ref()
                        .and_then(crate::services::format::html_preview_text);
                    tab.viewer_processing = false;
                    if tab.response_filter.is_some() {
                        return super::response::run_filter(tab);
                    }
                }
            }
        }
        AppMsg::SpreadsheetPreviewReady {
            generation,
            tab_id,
            result,
        } => {
            if let Some(tab) = state.tabs.get_mut(&tab_id)
                && tab.jobs.is_current(JobKind::Parse, generation)
            {
                tab.response_preview = crate::state::tabs::ResponsePreview::Spreadsheet(result);
            }
        }
        AppMsg::Formatted {
            generation,
            tab_id,
            target,
            text,
        } => {
            if let Some(tab) = state.tabs.get_mut(&tab_id) {
                if tab.jobs.is_current(JobKind::Format, generation) {
                    match target {
                        FormatTarget::RequestBody => {
                            tab.modified = true;
                            return tab.replace_body_text(text).map(|m| {
                                Message::Request(crate::message::RequestMsg::BodyEdited(m))
                            });
                        }
                    }
                }
            }
        }
        AppMsg::WindowCloseRequested(id) => {
            save_before_exit(state);
            // Everything is on disk. Shutting the runtime down would wait on
            // any blocking task still running (pretty-printing a big body,
            // say) while this process keeps the database locked.
            if !cfg!(test) && nothing_left_to_write(state) {
                std::process::exit(0);
            }
            return iced::window::close(id);
        }
        AppMsg::AutoSaveSession => {
            if state.session_changed_at.elapsed() >= AUTOSAVE_PAUSE {
                persist_session(state);
            }
        }
        AppMsg::StoreFailed(error) => {
            state.storage_error = Some(format!("Couldn't save: {error}"));
            // The failed write may have been the session's.
            state.session_dirty = true;
        }
        AppMsg::RequestSaveFailed { tab_id, error } => {
            if let Some(tab) = state.tabs.get_mut(&tab_id) {
                tab.modified = true;
            }
            state.status_message = Some(format!("Couldn't save the request: {error}"));
        }
        AppMsg::Frame(now) => state.splash = state.splash.advance(now),
        AppMsg::SplashSkipped => state.splash = crate::ui::splash::Splash::Done,
        AppMsg::DismissStatus(shown) => {
            if state.status_message.as_deref() == Some(shown.as_str()) {
                state.status_message = None;
            }
        }
        AppMsg::FocusUrlBar => return focus_url_bar(state),
        AppMsg::CycleTab(step) => {
            let count = state.tabs.tabs.len();
            if count > 1 {
                let next = (state.tabs.active as isize + step as isize).rem_euclid(count as isize);
                return Task::done(Message::Request(crate::message::RequestMsg::SwitchTab(
                    next as usize,
                )));
            }
        }
        AppMsg::MenuToggled(menu) => {
            state.chrome.open_menu = (state.chrome.open_menu != Some(menu)).then_some(menu);
        }
        AppMsg::MenuDismissed => state.chrome.open_menu = None,
        AppMsg::TabStripScrolled {
            offset,
            viewport,
            content,
        } => {
            state.chrome.strip = crate::app::StripScroll {
                offset,
                viewport,
                content,
            };
        }
        AppMsg::FocusNextField | AppMsg::FocusPreviousField if state.flow_canvas_has_keys() => {
            let backwards = matches!(msg, AppMsg::FocusPreviousField);
            return super::flows::handle(state, FlowMsg::SelectionMoved { backwards });
        }
        AppMsg::FocusNextField => {
            return if state.modal_open() {
                crate::ui::widgets::focus_nav::focus_next_in(crate::ui::layout::MODAL_ID)
            } else {
                crate::ui::widgets::focus_nav::focus_next()
            };
        }
        AppMsg::FocusPreviousField => {
            return if state.modal_open() {
                crate::ui::widgets::focus_nav::focus_previous_in(crate::ui::layout::MODAL_ID)
            } else {
                crate::ui::widgets::focus_nav::focus_previous()
            };
        }
        AppMsg::Noop => {}
    }
    Task::none()
}

#[cfg(test)]
mod response_tests {
    use super::*;
    #[cfg(feature = "js-scripts")]
    use crate::domain::environment::AppEnvironment;
    use crate::state::tabs::make_code_editor;
    use crate::test_support::TempDir;

    #[cfg(feature = "js-scripts")]
    fn env(id: &str, is_active: bool) -> AppEnvironment {
        AppEnvironment {
            id: id.into(),
            name: id.into(),
            variables: [("token".to_owned(), "old".to_owned())].into(),
            is_active,
            ..Default::default()
        }
    }

    /// The tab's request as it is now, and the generation it was sent under.
    fn send(state: &mut AppState) -> (u64, crate::domain::model::Request) {
        let tab = state.tabs.active_tab_mut();
        let (generation, _) = tab.jobs.start(JobKind::Request);
        (generation, tab.to_request())
    }

    fn respond(
        state: &mut AppState,
        generation: u64,
        request: crate::domain::model::Request,
        env_id: Option<&str>,
    ) {
        let result = HttpResult {
            tab_id: state.tabs.active_tab().id.clone(),
            env_id: env_id.map(str::to_owned),
            request,
            response: HttpResponse {
                status: 200,
                ..Default::default()
            },
        };
        let task = handle(state, AppMsg::HttpResponse { generation, result });
        crate::test_support::complete(state, task);
    }

    /// Ctrl+Enter sends again while a request is out. When the new send's
    /// pre-request script fails, that failure is the outcome, not the late
    /// response of the send it replaced.
    #[test]
    fn a_resend_whose_script_fails_shows_the_failure_not_the_older_response() {
        let dir = TempDir::new("response-resend-script");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state
            .tabs
            .active_tab_mut()
            .set_url("http://127.0.0.1:9/slow".to_owned());
        let (generation, request) = send(&mut state);
        state.tabs.active_tab_mut().is_loading = true;

        state.tabs.active_tab_mut().pre_request_editor = make_code_editor("set_env(", "txt");
        let task = crate::app::update::update(
            &mut state,
            Message::Request(crate::message::RequestMsg::Send),
        );
        respond(&mut state, generation, request, None);
        crate::test_support::complete(&mut state, task);

        let tab = state.tabs.active_tab();
        assert!(!tab.is_loading);
        let shown = tab
            .response
            .as_ref()
            .and_then(|r| r.error.as_deref())
            .unwrap_or_default();
        assert!(shown.starts_with("Pre-request script error"), "{shown:?}");
        let kind = tab
            .response_view
            .as_ref()
            .and_then(|v| v.failure.as_ref())
            .map(|f| f.kind);
        assert_eq!(kind, Some(crate::state::response_view::FailureKind::Script));
    }

    #[test]
    #[cfg(feature = "js-scripts")]
    fn test_scripts_write_to_the_environment_the_request_was_sent_with() {
        let dir = TempDir::new("response-env");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.tabs.active_tab_mut().test_editor =
            make_code_editor("pm.environment.set(\"token\", \"new\");", "txt");
        state.environments = vec![env("a", true), env("b", false)];
        let (generation, request) = send(&mut state);
        state.environments[0].is_active = false;
        state.environments[1].is_active = true;
        respond(&mut state, generation, request, Some("a"));
        assert_eq!(state.environments[0].variables["token"], "new");
        assert_eq!(
            state.environments[1].variables["token"], "old",
            "switched to after the send"
        );
    }

    #[test]
    fn checks_run_against_the_response_and_save_into_the_environment() {
        use rustman_core::checks::{Check, Extractor, Op, Subject, VariableScope};
        let dir = TempDir::new("response-checks");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let tab = state.tabs.active_tab_mut();
        tab.checks.rules = vec![
            Check::new(Subject::Status, Op::Equals, "200"),
            Check::new(Subject::Status, Op::Equals, "404"),
        ];
        tab.checks.extractors = vec![Extractor::new(
            Subject::Status,
            VariableScope::Environment,
            "code",
        )];
        state.environments = vec![crate::domain::environment::AppEnvironment {
            id: "a".into(),
            name: "a".into(),
            variables: Default::default(),
            is_active: true,
            ..Default::default()
        }];
        let (generation, request) = send(&mut state);
        respond(&mut state, generation, request, Some("a"));
        let results: Vec<_> = state
            .tabs
            .active_tab()
            .test_results
            .iter()
            .map(|r| (r.name.clone(), r.passed))
            .collect();
        assert_eq!(
            results,
            vec![
                ("status equals 200".to_owned(), true),
                ("status equals 404 (got 200)".to_owned(), false),
            ]
        );
        assert_eq!(state.environments[0].variables["code"], "200");
    }

    /// The test-script run on a response, which happens on the UI thread.
    /// Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "bench: test-script run per response"]
    fn test_script_run_time() {
        let mut tab = crate::state::tabs::RequestTabState::new();
        tab.test_editor = make_code_editor(
            "pm.test(\"ok\", () => pm.response.to.have.status(200))",
            "txt",
        );
        let request = tab.to_request();
        let response = HttpResponse {
            status: 200,
            body: "{}".into(),
            ..Default::default()
        };
        let runs = 20;
        for (label, script) in [
            ("no scripts", ""),
            ("one global test", "pm.test(\"g\", () => {})"),
        ] {
            let start = std::time::Instant::now();
            for _ in 0..runs {
                std::hint::black_box(run_tests(
                    &Engine,
                    &rustman_core::script::ScriptChain::single("Global test script", script),
                    &request,
                    &response,
                    None,
                ));
            }
            println!("{label}: {:?} per response", start.elapsed() / runs);
        }
    }

    #[test]
    fn a_timeout_too_short_to_use_is_reported_as_the_one_used() {
        let dir = TempDir::new("response-timeout");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        for (typed, used) in [(0, 30_000), (500, 30_000), (4_500, 4_500)] {
            state.default_timeout_ms = typed;
            assert_eq!(
                state.request_timeout(),
                std::time::Duration::from_millis(used)
            );
            assert_eq!(state.timeout_overridden(), typed != used);
        }
        state.default_timeout_ms = 500;
        let (generation, request) = send(&mut state);
        let result = HttpResult {
            tab_id: state.tabs.active_tab().id.clone(),
            env_id: None,
            request,
            response: HttpResponse {
                error: Some("Request timed out: operation timed out".into()),
                ..Default::default()
            },
        };
        let _ = handle(&mut state, AppMsg::HttpResponse { generation, result });
        let failure = state
            .tabs
            .active_tab()
            .response_view
            .as_ref()
            .and_then(|v| v.failure.clone())
            .unwrap();
        assert_eq!(failure.title, "Timed out after 30 s");
    }

    #[test]
    fn history_keeps_what_was_sent_under_an_id_of_its_own() {
        let dir = TempDir::new("response-history");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state
            .tabs
            .active_tab_mut()
            .set_url("https://sent.example/a".to_owned());
        for _ in 0..2 {
            let (generation, request) = send(&mut state);
            state
                .tabs
                .active_tab_mut()
                .set_url("https://edited.example/b".to_owned());
            respond(&mut state, generation, request, None);
            state
                .tabs
                .active_tab_mut()
                .set_url("https://sent.example/a".to_owned());
        }
        let [newer, older] = &state.history[..2] else {
            panic!("two entries")
        };
        assert_eq!(newer.url, "https://sent.example/a");
        assert_ne!(newer.id, older.id);
        assert_ne!(newer.id, state.tabs.active_tab().id);
    }
}

#[cfg(test)]
mod exit_tests {
    use super::*;
    use crate::state::git::GitJob;
    use crate::test_support::TempDir;

    #[test]
    fn the_process_ends_at_once_only_while_nothing_else_writes() {
        let dir = TempDir::new("fast-exit");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        assert!(nothing_left_to_write(&state));

        state.git.jobs.push(GitJob::Refresh);
        assert!(
            !nothing_left_to_write(&state),
            "a git job may be writing the working tree"
        );
    }
}
