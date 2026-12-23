use std::time::Duration;

use iced::Task;
use rustman_core::leaks::{Leak, find_leaks};
use rustman_core::run::{Runner, SendOptions};
use rustman_core::script::{ScriptChain, ScriptsOutcome, prepare};
use rustman_core::script_chain::{Listen, build_chain};
use rustman_core::store::{Change, WorkspaceStore};
use tokio_util::sync::CancellationToken;

use crate::{
    domain::collection::SavedRequest,
    domain::environment::AppEnvironment,
    domain::group::inherited_auth,
    domain::model::{AuthKind, Request},
    domain::oauth2::{OAuth2Auth, parse_token_response},
    domain::resolved::ResolvedRequest,
    jobs::JobKind,
    message::{AppMsg, FormatTarget, Message},
    services::format,
    services::http::{HttpResult, ReqwestTransport},
    state::tabs::{RequestTabState, TokenFetch},
};
use rustman_http::{EventSink, StreamUpdate};

use super::AppState;
use super::scripting::{self, Engine};

pub(crate) fn format_body(
    tab: &mut RequestTabState,
    text: String,
    target: FormatTarget,
) -> Task<Message> {
    let use_tabs = tab.body_indent_tabs;
    let tab_id = tab.id.clone();
    let (generation, cancel) = tab.jobs.start(JobKind::Format);
    Task::perform(
        async move {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => AppMsg::Noop,
                out = tokio::task::spawn_blocking(move || format::pretty_json(&text, use_tabs)) => {
                    match out {
                        Ok(Some(text)) => AppMsg::Formatted { generation, tab_id, target, text },
                        _ => AppMsg::Noop,
                    }
                }
            }
        },
        Message::App,
    )
}

/// Ends `tab`'s send before anything went out, with `error` as its outcome.
/// A send still out from before is dropped: its late response would
/// otherwise land over this one.
fn fail_before_sending(tab: &mut RequestTabState, error: String, timeout_ms: u64) {
    tab.jobs.cancel(JobKind::Request);
    tab.is_loading = false;
    tab.set_response(
        crate::domain::response::HttpResponse {
            error: Some(error),
            ..Default::default()
        },
        timeout_ms,
    );
}

/// Sends the active tab the way [`Runner::run`] does, split where the app
/// has to touch its state: the pre-request scripts run as a task, the send
/// follows in [`finish_pre_request`], and the test scripts run as a task
/// when its result arrives.
pub(crate) fn send_request(state: &mut AppState) -> Task<Message> {
    let (model, chain, collection_id) = {
        let tab = state.tabs.active_tab();
        (
            state.with_inherited_auth(tab, tab.to_request()),
            state.script_chain(tab, Listen::PreRequest),
            tab.saved_as
                .as_ref()
                .map(|(collection_id, _)| collection_id.clone()),
        )
    };
    let env = state.active_env().cloned();
    let tab = state.tabs.active_tab_mut();
    tab.is_loading = true;
    tab.forget_stream();
    tab.response = None;
    tab.script_error = None;
    tab.leak_warning.clear();
    tab.test_results.clear();
    let (generation, cancel) = tab.jobs.start(JobKind::Request);
    let tab_id = tab.id.clone();

    Task::perform(
        async move {
            tokio::select! {
                biased;
                () = cancel.cancelled() => AppMsg::Noop,
                ran = tokio::task::spawn_blocking(move || {
                    let (mut model, mut env) = (model, env);
                    let scripts = prepare(&Engine, &chain, &mut model, env.as_mut());
                    (model, env, scripts)
                }) => match ran {
                    Ok((model, env, scripts)) => AppMsg::PreRequestDone {
                        generation,
                        tab_id,
                        collection_id,
                        request: Box::new(model),
                        env,
                        scripts,
                    },
                    Err(_) => AppMsg::Noop,
                },
            }
        },
        Message::App,
    )
}

/// Applies what the pre-request scripts did, then sends `model` unless one
/// failed or the send was replaced while they ran.
pub(crate) fn finish_pre_request(
    state: &mut AppState,
    generation: u64,
    tab_id: &str,
    collection_id: Option<&str>,
    model: Request,
    env: Option<AppEnvironment>,
    mut scripts: ScriptsOutcome,
) -> Task<Message> {
    let env_id = env.as_ref().map(|e| e.id.clone());
    scripting::apply_env_changes(state, env, &scripts);
    scripting::save_collection_changes(state, collection_id, &scripts);
    scripting::save_global_changes(state, &scripts);
    let timeout = state.timeout_for(model.timeout_ms);
    let timeout_ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    if !tab.jobs.is_current(JobKind::Request, generation) {
        return Task::none();
    }
    if let Some(error) = scripts.error.take() {
        tab.script_error = Some(error.clone());
        fail_before_sending(tab, error, timeout_ms);
        return Task::none();
    }
    if scripts.next.is_some() {
        scripts
            .logs
            .push("setNextRequest applies in the runner only and was ignored".to_owned());
    }
    if scripts.skipped {
        scripts
            .logs
            .push("Skipped by script: pm.execution.skipRequest()".to_owned());
        if let Some(tab) = state.tabs.get_mut(tab_id) {
            tab.set_script_logs(scripts.logs);
            fail_before_sending(
                tab,
                "Skipped by script: nothing was sent".to_owned(),
                timeout_ms,
            );
        }
        return Task::none();
    }
    if let Some(question) = state.protection_question(tab_id, &model.method) {
        if let Some(tab) = state.tabs.get_mut(tab_id) {
            tab.set_script_logs(scripts.logs);
            fail_before_sending(
                tab,
                format!(
                    "Not sent: {} is protected and this {} was not confirmed",
                    question.env_name, question.method
                ),
                timeout_ms,
            );
        }
        state.protection.pending.get_or_insert(question);
        return Task::none();
    }
    let leaks = state.leaks_in(tab_id, &model);
    if let Some(tab) = state.tabs.get_mut(tab_id)
        && !leaks.is_empty()
        && tab.accepted_leaks != leaks
    {
        tab.set_script_logs(scripts.logs);
        tab.is_loading = false;
        tab.leak_warning = leaks;
        return Task::none();
    }
    let transport = match state.transport() {
        Ok(transport) => transport,
        Err(e) => {
            if let Some(tab) = state.tabs.get_mut(tab_id) {
                fail_before_sending(
                    tab,
                    format!("Couldn't set up the HTTP client: {e}"),
                    timeout_ms,
                );
            }
            return Task::none();
        }
    };
    let (updates, received) = tokio::sync::mpsc::channel(STREAM_BACKLOG);
    let stop = CancellationToken::new();
    let runner = Runner::new(
        transport.with_events(EventSink {
            updates,
            stop: stop.clone(),
        }),
        send_options(timeout, model.retry),
    );
    let Some(tab) = state.tabs.tabs.iter().find(|t| t.id == tab_id) else {
        return Task::none();
    };
    let active_env = state.effective_env_for(tab);
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    tab.set_script_logs(scripts.logs);
    tab.sent_unresolved = model.unresolved(active_env.as_ref());
    let (generation, cancel) = tab.jobs.start(JobKind::Request);
    let tab_id = tab.id.clone();
    let streamed = stream_updates(received, generation, tab_id.clone(), stop);

    let answered = Task::perform(
        async move {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => None,
                execution = runner.execute(model.resolve(active_env.as_ref())) => {
                    Some(HttpResult { tab_id, env_id, request: model, response: execution.into() })
                }
            }
        },
        move |outcome| match outcome {
            Some(result) => Message::App(AppMsg::HttpResponse { generation, result }),
            None => Message::App(AppMsg::Noop),
        },
    );
    Task::batch([answered, streamed])
}

/// Updates of an event stream waiting for the reducer; a full backlog slows
/// the stream down instead of growing.
const STREAM_BACKLOG: usize = 32;

fn stream_updates(
    received: tokio::sync::mpsc::Receiver<StreamUpdate>,
    generation: u64,
    tab_id: String,
    stop: CancellationToken,
) -> Task<Message> {
    let updates = futures_util::stream::unfold(received, |mut received| async move {
        received.recv().await.map(|update| (update, received))
    });
    Task::run(updates, move |update| {
        Message::App(AppMsg::StreamUpdate {
            generation,
            tab_id: tab_id.clone(),
            stop: stop.clone(),
            update,
        })
    })
}

pub(crate) fn send_options(
    timeout: Duration,
    retry: Option<rustman_core::retry::Retry>,
) -> SendOptions {
    SendOptions {
        timeout,
        retry,
        ..SendOptions::default()
    }
}

impl AppState {
    pub(crate) fn leaks_in(&self, tab_id: &str, model: &Request) -> Vec<Leak> {
        let Some(tab) = self.tabs.tabs.iter().find(|t| t.id == tab_id) else {
            return Vec::new();
        };
        let env = self.effective_env_for(tab);
        find_leaks(
            &model.resolve(env.as_ref()),
            &self.secrets_for(tab),
            self.active_env(),
        )
    }

    /// The scripts that run before `tab`'s own in `listen`'s phase: the
    /// global one, then those of the collection and folders it is saved in.
    pub(crate) fn script_chain(&self, tab: &RequestTabState, listen: Listen) -> ScriptChain {
        let global = match listen {
            Listen::PreRequest => self.global_pre_request_editor.content(),
            Listen::Test => self.global_test_editor.content(),
        };
        let saved = tab
            .saved_as
            .as_ref()
            .and_then(|(collection_id, request_id)| {
                let collection = self.collections.iter().find(|c| &c.id == collection_id)?;
                let group_id = self
                    .requests
                    .get(collection_id)
                    .and_then(|requests| requests.iter().find(|r| &r.id == request_id))
                    .and_then(|r| r.group_id.as_deref());
                Some(build_chain(
                    &global,
                    collection,
                    &self.groups,
                    group_id,
                    listen,
                ))
            });
        let mut chain = saved.unwrap_or_else(|| {
            let label = match listen {
                Listen::PreRequest => "Global pre-request script",
                Listen::Test => "Global test script",
            };
            ScriptChain::single(label, &global)
        });
        chain.globals = rustman_core::script_chain::variable_pairs(&self.globals);
        chain.secrets.add_variables(&self.globals);
        if let Ok(client) = self.http() {
            chain.fetch = rustman_http::TransportFetch::handle(client.clone());
        }
        if listen == Listen::Test
            && let Some((collection_id, _)) = &tab.saved_as
        {
            chain.contract = self
                .contracts
                .get(collection_id)
                .cloned()
                .unwrap_or_default();
        }
        chain
    }

    /// `request` with the auth it inherits filled in from its folders and
    /// collection. A tab that was never saved has no parent, so inheriting
    /// sends nothing.
    pub(crate) fn with_inherited_auth(
        &self,
        tab: &RequestTabState,
        mut request: Request,
    ) -> Request {
        if request.auth.active != AuthKind::Inherit {
            return request;
        }
        let parent = tab
            .saved_as
            .as_ref()
            .and_then(|(collection_id, request_id)| {
                let collection = self.collections.iter().find(|c| &c.id == collection_id)?;
                let group_id = self
                    .requests
                    .get(collection_id)
                    .and_then(|requests| requests.iter().find(|r| &r.id == request_id))
                    .and_then(|r| r.group_id.as_deref());
                Some(inherited_auth(collection, &self.groups, group_id))
            })
            .unwrap_or_default();
        request.auth = request.auth.resolved_against(&parent);
        request
    }
}

pub(crate) struct TokenCall {
    request: ResolvedRequest<'static>,
    runner: Runner<ReqwestTransport>,
}

impl TokenCall {
    pub(crate) fn run(
        self,
        cancel: CancellationToken,
        done: impl FnOnce(Result<String, String>) -> Message + Send + 'static,
    ) -> Task<Message> {
        let Self { request, runner } = self;
        Task::perform(
            async move {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => None,
                    execution = runner.execute(request) => Some(match execution.outcome {
                        Ok(response) => parse_token_response(response.status, &response.body)
                            .map_err(|error| error.to_string()),
                        Err(error) => Err(error.to_string()),
                    }),
                }
            },
            move |outcome| match outcome {
                Some(result) => done(result),
                None => Message::App(AppMsg::Noop),
            },
        )
    }
}

pub(crate) fn token_call(
    state: &mut AppState,
    oauth2: &OAuth2Auth,
    env: Option<&AppEnvironment>,
) -> Result<TokenCall, String> {
    let request = oauth2
        .token_request(env)
        .map_err(|error| error.to_string())?;
    let client = state
        .http()
        .map_err(|error| format!("Couldn't set up the HTTP client: {error}"))?
        .clone();
    let runner = Runner::new(
        ReqwestTransport::new(client),
        send_options(state.request_timeout(), None),
    );
    Ok(TokenCall { request, runner })
}

pub(crate) fn fetch_oauth2_token(state: &mut AppState) -> Task<Message> {
    let env = state.effective_env();
    let oauth2 = state.tabs.active_tab().oauth2.clone();
    let call = match token_call(state, &oauth2, env.as_ref()) {
        Ok(call) => call,
        Err(error) => {
            state.tabs.active_tab_mut().token_fetch = TokenFetch::Failed(error);
            return Task::none();
        }
    };
    let tab = state.tabs.active_tab_mut();
    tab.token_fetch = TokenFetch::Fetching;
    let (generation, cancel) = tab.jobs.start(JobKind::Token);
    let tab_id = tab.id.clone();
    call.run(cancel, move |result| {
        Message::App(AppMsg::OAuth2TokenFetched {
            generation,
            tab_id,
            result,
        })
    })
}

/// Where a saved request lives.
pub(crate) struct Placement {
    pub collection_id: String,
    pub group_id: Option<String>,
    pub sort_order: i64,
}

impl Placement {
    /// After the last request directly in `group_id`, or in the collection's
    /// root without one.
    pub(crate) fn last_in(
        state: &AppState,
        collection_id: String,
        group_id: Option<String>,
    ) -> Self {
        let parent = group_id.as_deref().unwrap_or(&collection_id);
        let sort_order = state.requests.get(&collection_id).map_or(0, |reqs| {
            crate::app::tree::next_request_order(reqs, parent, group_id.is_none())
        });
        Self {
            collection_id,
            group_id,
            sort_order,
        }
    }
}

/// The request tab `tab_id` is saved as and where it lives, while that
/// place still exists. A request missing from a live collection goes back
/// to its root.
pub(crate) fn current_placement(state: &AppState, tab_id: &str) -> Option<(String, Placement)> {
    let (collection_id, request_id) = state
        .tabs
        .tabs
        .iter()
        .find(|t| t.id == tab_id)?
        .saved_as
        .clone()?;
    if !state.collections.iter().any(|c| c.id == collection_id) {
        return None;
    }
    let existing = state
        .requests
        .get(&collection_id)
        .and_then(|reqs| reqs.iter().find(|r| r.id == request_id));
    let placement = match existing {
        Some(r)
            if r.group_id
                .as_ref()
                .is_some_and(|g| !state.groups.iter().any(|x| &x.id == g)) =>
        {
            return None;
        }
        Some(r) => Placement {
            collection_id,
            group_id: r.group_id.clone(),
            sort_order: r.sort_order,
        },
        None => Placement::last_in(state, collection_id, None),
    };
    Some((request_id, placement))
}

/// Writes tab `tab_id` as request `request_id` at `placement`, binds the
/// tab to it and reveals it in the tree.
pub(crate) fn save_request(
    state: &mut AppState,
    tab_id: &str,
    request_id: String,
    placement: Placement,
) -> Task<Message> {
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    let mut model = tab.to_request();
    model.id = request_id.clone().into();
    model.collection_id = placement.collection_id.clone().into();
    model.group_id = placement.group_id.clone().map(Into::into);
    model.sort_order = placement.sort_order;
    let req = SavedRequest::from(model);
    tab.saved_as = Some((placement.collection_id.clone(), request_id.clone()));
    // Saved once the write is queued; one that fails marks the tab unsaved
    // again (`AppMsg::RequestSaveFailed`).
    match &state.store {
        Some(store) if store.writable() => {
            tab.modified = false;
            state.status_message = Some("Saved!".to_owned());
            let (tab_id, request) = (tab_id.to_owned(), Box::new(req.clone()));
            store.write_with(
                move |store| store.apply(&[Change::PutRequest(request)]),
                move |error| Message::App(AppMsg::RequestSaveFailed { tab_id, error }),
            );
        }
        Some(_) => {
            state.status_message =
                Some("Couldn't save the request: this window is read-only".to_owned())
        }
        None => {
            state.status_message =
                Some("Couldn't save the request: the database isn't open".to_owned())
        }
    }
    let bucket = state
        .requests
        .entry(placement.collection_id.clone())
        .or_default();
    match bucket.iter_mut().find(|r| r.id == request_id) {
        Some(existing) => *existing = req,
        None => bucket.push(req),
    }
    reveal(state, &placement);
    Task::none()
}

fn reveal(state: &mut AppState, placement: &Placement) {
    let Some(mut current) = placement.group_id.clone() else {
        state
            .sidebar
            .expanded
            .insert(placement.collection_id.clone());
        return;
    };
    loop {
        state.sidebar.expanded.insert(current.clone());
        let Some(g) = state.groups.iter().find(|g| g.id == current) else {
            break;
        };
        if g.parent_is_collection {
            state.sidebar.expanded.insert(g.parent_id.clone());
            break;
        }
        current = g.parent_id.clone();
    }
}

#[cfg(test)]
mod inheritance_tests {
    use crate::domain::collection::{Collection, SavedRequest};
    use crate::domain::group::Group;
    use crate::domain::model::{Auth, AuthKind, AuthSettings};
    use crate::domain::request::AuthType;
    use crate::state::tabs::RequestTabState;

    fn bearer(token: &str) -> AuthSettings {
        let mut auth = AuthSettings {
            active: AuthKind::Bearer,
            ..AuthSettings::default()
        };
        auth.bearer.token = token.into();
        auth
    }

    fn state_with_saved_request(
        auth_type: AuthType,
    ) -> (
        crate::app::AppState,
        crate::test_support::TempDir,
        RequestTabState,
    ) {
        let dir = crate::test_support::TempDir::new("inherit-send");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut collection = Collection::new("API".into());
        collection.auth = bearer("collection");
        let folder = {
            let mut group = Group::new(collection.id.clone(), true, "Admin".into(), 0);
            group.auth = bearer("folder");
            group
        };
        let mut request = SavedRequest::new_in_group(
            collection.id.clone(),
            Some(folder.id.clone()),
            "r".into(),
            0,
        );
        request.auth_type = auth_type;
        state
            .requests
            .insert(collection.id.clone(), vec![request.clone()]);
        state.collections.push(collection);
        state.groups.push(folder);
        (state, dir, RequestTabState::from_saved(&request))
    }

    fn sent_auth(state: &crate::app::AppState, tab: &RequestTabState) -> Auth<String> {
        state
            .with_inherited_auth(tab, tab.to_request())
            .resolve(None)
            .auth
    }

    #[test]
    fn a_saved_request_that_inherits_sends_its_folders_auth() {
        let (state, _dir, tab) = state_with_saved_request(AuthType::Inherit);
        assert_eq!(
            sent_auth(&state, &tab),
            Auth::Bearer {
                token: "folder".into()
            }
        );
    }

    #[test]
    fn a_request_with_its_own_auth_ignores_the_parents() {
        let (state, _dir, tab) = state_with_saved_request(AuthType::None);
        assert_eq!(sent_auth(&state, &tab), Auth::None);
    }

    #[test]
    fn a_tab_that_was_never_saved_has_nothing_to_inherit() {
        let (state, _dir, _) = state_with_saved_request(AuthType::Inherit);
        let mut tab = RequestTabState::new();
        tab.auth_type = AuthType::Inherit;
        assert_eq!(sent_auth(&state, &tab), Auth::None);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;
    use crate::domain::environment::AppEnvironment;
    use crate::domain::request::KeyValue;
    #[cfg(feature = "js-scripts")]
    use crate::domain::request::{BodyType, HttpMethod};
    #[cfg(feature = "js-scripts")]
    use crate::state::tabs::make_code_editor;
    use crate::test_support::{TempDir, complete};

    /// Serves one request with `200 ok`, yielding the raw request it got.
    /// Join it only once a response arrived, so it can't wait forever.
    fn serve_once() -> (String, JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(30)))
                .unwrap();
            let mut raw = Vec::new();
            let mut buf = [0; 4096];
            let complete = |raw: &[u8]| {
                let text = String::from_utf8_lossy(raw);
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    return false;
                };
                let length = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                body.len() >= length
            };
            while !complete(&raw) {
                let n = stream.read(&mut buf).unwrap();
                assert!(n > 0, "the client closed before sending the whole request");
                raw.extend_from_slice(&buf[..n]);
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            String::from_utf8_lossy(&raw).into_owned()
        });
        (url, server)
    }

    #[test]
    fn a_request_s_own_timeout_is_used_instead_of_the_global_one() {
        let dir = TempDir::new("send-own-timeout");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.default_timeout_ms = 60_000;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/slow", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_secs(5));
            drop(stream);
        });
        let tab = state.tabs.active_tab_mut();
        tab.url = url;
        tab.timeout_text = "1000".into();

        let started = std::time::Instant::now();
        let task = send_request(&mut state);
        complete(&mut state, task);

        assert!(
            started.elapsed() < Duration::from_secs(4),
            "{:?}",
            started.elapsed()
        );
        let error = state
            .tabs
            .active_tab()
            .response
            .as_ref()
            .and_then(|r| r.error.clone());
        assert!(error.is_some(), "the request timed out");
        server.join().unwrap();
    }

    #[test]
    fn a_short_or_missing_own_timeout_falls_back_to_the_global_one() {
        let dir = TempDir::new("own-timeout-fallback");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.default_timeout_ms = 45_000;
        assert_eq!(state.timeout_for(None), Duration::from_secs(45));
        assert_eq!(state.timeout_for(Some(500)), Duration::from_secs(45));
        assert_eq!(state.timeout_for(Some(2000)), Duration::from_secs(2));
    }

    #[test]
    fn names_nothing_defines_are_reported_after_the_send_and_a_script_can_define_them() {
        let dir = TempDir::new("send-unresolved");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: std::collections::HashMap::new(),
            is_active: true,
            ..Default::default()
        }];
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.url = format!("{url}?q={{{{query}}}}");
        tab.headers = vec![KeyValue {
            id: "h".into(),
            key: "X-Token".into(),
            value: "{{token}}".into(),
            enabled: true,
            description: String::new(),
        }];
        if cfg!(feature = "js-scripts") {
            tab.pre_request_editor = crate::state::tabs::make_code_editor(
                "pm.environment.set(\"token\", \"from-script\");",
                "js",
            );
        }

        let task = send_request(&mut state);
        complete(&mut state, task);
        server.join().unwrap();

        let expected: &[&str] = if cfg!(feature = "js-scripts") {
            &["query"]
        } else {
            &["query", "token"]
        };
        assert_eq!(state.tabs.active_tab().sent_unresolved, expected);
        std::hint::black_box(crate::ui::layout::view(&state));
        let _ = crate::app::update::update(
            &mut state,
            Message::Request(crate::message::RequestMsg::UnresolvedNoticeDismissed),
        );
        assert!(state.tabs.active_tab().sent_unresolved.is_empty());
    }

    #[test]
    #[cfg(feature = "js-scripts")]
    fn a_runaway_pre_request_script_does_not_hold_the_reducer() {
        let dir = TempDir::new("send-runaway-script");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let tab = state.tabs.active_tab_mut();
        tab.url = "http://127.0.0.1:9/".to_owned();
        tab.pre_request_editor = make_code_editor("while (true) {}", "txt");

        let started = std::time::Instant::now();
        let task = send_request(&mut state);

        assert!(
            started.elapsed() < Duration::from_millis(500),
            "send_request ran the script itself"
        );
        assert!(state.tabs.active_tab().is_loading);
        complete(&mut state, task);
        let tab = state.tabs.active_tab();
        assert!(!tab.is_loading);
        assert!(
            tab.script_error
                .as_deref()
                .is_some_and(|e| e.starts_with("Pre-request script error")),
            "{:?}",
            tab.script_error
        );
    }

    #[test]
    #[cfg(feature = "js-scripts")]
    fn scripts_shape_the_request_that_is_sent_and_test_what_was_sent() {
        let dir = TempDir::new("send-with-scripts");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: [("token".to_owned(), "old".to_owned())].into(),
            is_active: true,
            ..Default::default()
        }];
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.url = url;
        tab.method = HttpMethod::Post;
        tab.body_type = BodyType::Text;
        tab.reset_body_editor("typed");
        tab.headers = vec![KeyValue {
            id: "h".into(),
            key: "X-Token".into(),
            value: "{{token}}".into(),
            enabled: true,
            description: String::new(),
        }];
        tab.pre_request_editor = make_code_editor(
            "pm.environment.set(\"token\", \"new\");\npm.request.body.raw = \"sent\";",
            "txt",
        );
        tab.test_editor = make_code_editor(
            "pm.test(\"saw the sent body\", () => pm.expect(pm.request.body.raw).to.equal(\"sent\"));",
            "txt",
        );

        let task = send_request(&mut state);
        complete(&mut state, task);

        let tab = state.tabs.active_tab();
        assert_eq!(tab.response.as_ref().and_then(|r| r.error.clone()), None);
        let wire = server.join().unwrap();
        assert!(
            wire.to_ascii_lowercase().contains("x-token: new"),
            "set_env then {{{{token}}}}: {wire}"
        );
        assert!(
            wire.ends_with("\r\n\r\nsent"),
            "set_body is what goes out: {wire}"
        );
        assert_eq!(tab.script_error, None);
        let results: Vec<_> = tab
            .test_results
            .iter()
            .map(|t| (t.name.as_str(), t.passed))
            .collect();
        assert_eq!(
            results,
            [("saw the sent body", true)],
            "body() in a test is the body sent"
        );
    }

    #[test]
    fn collection_variables_reach_the_wire_and_the_environment_wins_a_clash() {
        let dir = TempDir::new("send-with-collection-variables");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        let mut collection = crate::domain::collection::Collection::new("API".into());
        collection.variables = ["from_collection", "shared"]
            .map(|key| crate::domain::variable::Variable {
                id: key.into(),
                key: key.into(),
                value: format!("collection-{key}"),
                ..crate::domain::variable::Variable::new_empty()
            })
            .to_vec();
        let collection_id = collection.id.clone();
        state.collections.push(collection);
        state.environments = vec![AppEnvironment {
            id: "env".into(),
            name: "env".into(),
            variables: [("shared".to_owned(), "environment".to_owned())].into(),
            is_active: true,
            ..Default::default()
        }];
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.saved_as = Some((collection_id, "request".into()));
        tab.url = url;
        tab.headers = ["from_collection", "shared"]
            .map(|key| KeyValue {
                id: key.into(),
                key: format!("X-{key}"),
                value: format!("{{{{{key}}}}}"),
                enabled: true,
                description: String::new(),
            })
            .to_vec();

        let task = send_request(&mut state);
        complete(&mut state, task);

        let wire = server.join().unwrap().to_ascii_lowercase();
        assert!(
            wire.contains("x-from_collection: collection-from_collection"),
            "{wire}"
        );
        assert!(wire.contains("x-shared: environment"), "{wire}");
    }

    fn secret_env(allowed_hosts: &str) -> crate::domain::environment::AppEnvironment {
        crate::domain::environment::AppEnvironment {
            id: "prod".into(),
            name: "production".into(),
            variables: [("token".to_owned(), "s3cret-value".to_owned())].into(),
            secret: ["token".to_owned()].into(),
            is_active: true,
            allowed_hosts: allowed_hosts.into(),
            ..Default::default()
        }
    }

    fn act(state: &mut crate::app::AppState, msg: crate::message::RequestMsg) {
        let task = crate::app::update::update(state, crate::message::Message::Request(msg));
        complete(state, task);
    }

    #[test]
    fn a_secret_in_the_query_waits_for_an_answer_and_is_asked_about_once() {
        use crate::message::RequestMsg;
        let dir = TempDir::new("leak-query");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![secret_env("")];
        state.tabs.active_tab_mut().url = "http://127.0.0.1:1/x?key={{token}}".into();
        act(&mut state, RequestMsg::Send);
        let tab = state.tabs.active_tab();
        assert!(tab.response.is_none() && !tab.is_loading);
        assert_eq!(tab.leak_warning.len(), 1);
        std::hint::black_box(crate::ui::layout::view(&state));

        act(&mut state, RequestMsg::LeakDismissed);
        assert!(state.tabs.active_tab().leak_warning.is_empty());
        assert!(state.tabs.active_tab().response.is_none());

        act(&mut state, RequestMsg::Send);
        act(&mut state, RequestMsg::LeakAccepted);
        assert!(state.tabs.active_tab().response.is_some());

        state.tabs.active_tab_mut().response = None;
        act(&mut state, RequestMsg::Send);
        assert!(state.tabs.active_tab().response.is_some());
    }

    #[test]
    fn a_secret_goes_to_another_host_only_after_send_anyway() {
        use crate::message::RequestMsg;
        let dir = TempDir::new("leak-host");
        let mut state = crate::app::scratch_state(dir.path().to_path_buf());
        state.environments = vec![secret_env("api.example.com")];
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.url = url;
        tab.headers = vec![crate::domain::request::KeyValue {
            key: "X-Token".into(),
            value: "{{token}}".into(),
            ..crate::domain::request::KeyValue::new_empty()
        }];
        act(&mut state, RequestMsg::Send);
        assert!(matches!(
            state.tabs.active_tab().leak_warning.as_slice(),
            [rustman_core::leaks::Leak::OutsideAllowedHosts { .. }]
        ));
        act(&mut state, RequestMsg::LeakAccepted);
        assert!(server.join().unwrap().contains("s3cret-value"));

        state.environments[0].allowed_hosts = "127.0.0.1".into();
        let (url, server) = serve_once();
        let tab = state.tabs.active_tab_mut();
        tab.url = url;
        tab.accepted_leaks.clear();
        act(&mut state, RequestMsg::Send);
        assert!(server.join().unwrap().contains("s3cret-value"));
    }

    #[test]
    fn a_masked_history_entry_sends_with_the_saved_request_s_credentials() {
        use crate::message::{Message, RequestMsg, SettingsMsg, SidebarMsg};
        let dir = TempDir::new("history-mask");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let collection = crate::domain::collection::Collection::new("Shop".into());
        let mut saved =
            crate::domain::collection::SavedRequest::new_in(collection.id.clone(), "Orders".into());
        let (url, server) = serve_once();
        saved.url = url;
        saved.headers = vec![crate::domain::request::KeyValue {
            key: "Authorization".into(),
            value: "Bearer s3cret-value".into(),
            ..crate::domain::request::KeyValue::new_empty()
        }];
        let source = saved.id.clone();
        state.collections = vec![collection.clone()];
        state
            .requests
            .insert(collection.id.clone(), vec![saved.clone()]);
        let mut tab = RequestTabState::from_saved(&saved);
        tab.saved_as = Some((collection.id, source.clone()));
        state.tabs.tabs.push(tab);
        state.tabs.active = state.tabs.tabs.len() - 1;
        act(&mut state, RequestMsg::Send);
        assert!(server.join().unwrap().contains("Bearer s3cret-value"));

        let id = state.history[0].id.clone();
        let stored = crate::services::storage::history_entry(&state.db(), &id)
            .unwrap()
            .unwrap();
        assert_eq!(stored.source.as_deref(), Some(source.as_str()));
        assert!(!serde_json::to_string(&stored).unwrap().contains("s3cret"));

        let task = crate::app::update::update(
            &mut state,
            Message::Sidebar(SidebarMsg::HistoryEntryOpened(id.clone())),
        );
        complete(&mut state, task);
        assert_eq!(state.status_message, None);
        let (url, server) = serve_once();
        state.tabs.active_tab_mut().url = url;
        act(&mut state, RequestMsg::Send);
        assert!(server.join().unwrap().contains("Bearer s3cret-value"));

        state.requests.clear();
        let task = crate::app::update::update(
            &mut state,
            Message::Sidebar(SidebarMsg::HistoryEntryOpened(id)),
        );
        complete(&mut state, task);
        assert_eq!(state.tabs.active_tab().headers[0].value, "");
        assert!(state.status_message.is_some());

        let _ = crate::app::update::update(
            &mut state,
            Message::Settings(SettingsMsg::HistoryMaskToggled),
        );
        assert!(crate::app::session::session_from_state(&state).history_keeps_secrets);
    }
}
