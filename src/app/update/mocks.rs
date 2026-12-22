use iced::Task;
use iced::futures::SinkExt;
use rustman_core::domain::request::KeyValue;
use rustman_core::example::SavedExample;
use rustman_core::mock::{Mock, MockEngine};
use rustman_core::store::Change;
use rustman_serve::{MockServer, ServeEvent};
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::domain::collection::SavedRequest;
use crate::message::{Message, MocksMsg, SidebarMsg};
use crate::state::mocks::{BASE_URL_VARIABLE, Hit, MatcherKind, MockField, MockForm, RunningMock};

const EVENTS_BUFFERED: usize = 256;

pub(super) fn handle(state: &mut AppState, msg: MocksMsg) -> Task<Message> {
    match msg {
        MocksMsg::SettingsToggled(id) => toggle_settings(state, id),
        MocksMsg::Started(id) => return start(state, &id),
        MocksMsg::Stopped(id) => {
            if let Some(running) = state.mock_panel.running.get(&id) {
                running.cancel.cancel();
            }
        }
        MocksMsg::AutoStartToggled(id) => {
            edit(state, &id, |mock| mock.auto_start = !mock.auto_start);
        }
        MocksMsg::CorsToggled(id) => {
            edit(state, &id, |mock| mock.options.cors = !mock.options.cors);
        }
        MocksMsg::SpecToggled(id) => edit(state, &id, |mock| {
            mock.options.use_spec = !mock.options.use_spec;
        }),
        MocksMsg::ValidationToggled(id) => edit(state, &id, |mock| {
            mock.options.validate = !mock.options.validate;
        }),
        MocksMsg::FieldEdited(field, text) => edit_field(state, field, text),
        MocksMsg::MatcherToggled {
            collection_id,
            request_id,
            kind,
            name,
        } => edit(state, &collection_id, |mock| {
            toggle_matcher(mock, request_id, kind, name);
        }),
        MocksMsg::BaseUrlCopied(id) => {
            if let Some(url) = base_url(state, &id) {
                state.status_message = Some(format!("Copied {url}"));
                return iced::clipboard::write::<Message>(url);
            }
        }
        MocksMsg::BaseUrlSaved {
            collection_id,
            env_id,
        } => save_base_url(state, &collection_id, &env_id),
        MocksMsg::HitOpened(request_id) => {
            return super::update(
                state,
                Message::Sidebar(SidebarMsg::RequestOpened(request_id)),
            );
        }
        MocksMsg::RequestFromHit(hit_id) => request_from_hit(state, hit_id),
        MocksMsg::HitsCleared => state.mock_panel.hits.clear(),
        MocksMsg::Event {
            collection_id,
            generation,
            event,
        } => on_event(state, collection_id, generation, event),
    }
    Task::none()
}

fn mock_of<'a>(state: &'a AppState, collection_id: &str) -> Option<&'a Mock> {
    state
        .mocks
        .iter()
        .find(|mock| mock.collection_id == collection_id)
}

/// Changes and stores a collection's mock, making it on first use.
fn edit(state: &mut AppState, collection_id: &str, change: impl FnOnce(&mut Mock)) {
    if !state.collections.iter().any(|c| c.id == collection_id) {
        return;
    }
    let mut mock = mock_of(state, collection_id)
        .cloned()
        .unwrap_or_else(|| Mock::new(collection_id.to_owned()));
    change(&mut mock);
    state.write(vec![Change::PutMock(mock.clone())]);
    match state.mocks.iter_mut().find(|known| known.id == mock.id) {
        Some(known) => *known = mock,
        None => state.mocks.push(mock),
    }
}

fn toggle_settings(state: &mut AppState, collection_id: String) {
    state.sidebar.context_menu = None;
    let is_open = state
        .mock_panel
        .form
        .as_ref()
        .is_some_and(|form| form.collection_id == collection_id);
    state.mock_panel.form = (!is_open).then(|| {
        let mock = mock_of(state, &collection_id)
            .cloned()
            .unwrap_or_else(|| Mock::new(collection_id));
        MockForm::of(&mock)
    });
}

/// Keeps what was typed, and stores it once it reads as a value.
fn edit_field(state: &mut AppState, field: MockField, text: String) {
    let Some(form) = state.mock_panel.form.as_mut() else {
        return;
    };
    let slot = match field {
        MockField::Port => &mut form.port,
        MockField::BasePath => &mut form.base_path,
        MockField::MinMs => &mut form.min_ms,
        MockField::MaxMs => &mut form.max_ms,
    };
    if field != MockField::BasePath && !text.bytes().all(|b| b.is_ascii_digit()) {
        return;
    }
    *slot = text;
    let form = form.clone();
    let number = |text: &str| {
        if text.is_empty() {
            Some(0)
        } else {
            text.parse::<u32>().ok()
        }
    };
    let collection_id = form.collection_id.clone();
    match field {
        MockField::Port => {
            let port = form.port.parse::<u16>().ok().filter(|port| *port > 0);
            if port.is_some() || form.port.is_empty() {
                edit(state, &collection_id, |mock| mock.port = port);
            }
        }
        MockField::BasePath => edit(state, &collection_id, |mock| {
            form.base_path
                .trim()
                .clone_into(&mut mock.options.base_path);
        }),
        MockField::MinMs | MockField::MaxMs => {
            if let (Some(min_ms), Some(max_ms)) = (number(&form.min_ms), number(&form.max_ms)) {
                edit(state, &collection_id, |mock| {
                    mock.options.latency = rustman_core::mock::Latency {
                        min_ms,
                        max_ms: if form.max_ms.is_empty() {
                            min_ms
                        } else {
                            max_ms
                        },
                    };
                });
            }
        }
    }
}

fn toggle_matcher(mock: &mut Mock, request_id: String, kind: MatcherKind, name: String) {
    let matchers = mock.options.matchers.entry(request_id.clone()).or_default();
    let names = match kind {
        MatcherKind::Param => &mut matchers.params,
        MatcherKind::Header => &mut matchers.headers,
    };
    let before = names.len();
    names.retain(|known| *known != name);
    if names.len() == before {
        names.push(name);
    }
    if matchers.params.is_empty() && matchers.headers.is_empty() {
        mock.options.matchers.remove(&request_id);
    }
}

pub(super) fn engine_of(state: &AppState, collection_id: &str) -> Option<MockEngine> {
    let collection = state.collections.iter().find(|c| c.id == collection_id)?;
    let tree = crate::app::tree::collection_from_state(state, collection);
    let options = mock_of(state, collection_id)
        .map(|mock| mock.options.clone())
        .unwrap_or_default();
    let contract = state
        .contracts
        .get(collection_id)
        .cloned()
        .unwrap_or_default();
    Some(MockEngine::new(tree.all_requests(), options).with_contract(contract))
}

fn start(state: &mut AppState, collection_id: &str) -> Task<Message> {
    if state.mock_panel.is_running(collection_id) {
        return Task::none();
    }
    edit(state, collection_id, |_| {});
    let Some(engine) = engine_of(state, collection_id) else {
        return Task::none();
    };
    let port = mock_of(state, collection_id)
        .and_then(|mock| mock.port)
        .unwrap_or(0);
    let server = MockServer::new(engine);
    let cancel = CancellationToken::new();
    let generation = state.mock_panel.next_number();
    state.mock_panel.errors.remove(collection_id);
    state.mock_panel.running.insert(
        collection_id.to_owned(),
        RunningMock {
            generation,
            server: server.clone(),
            cancel: cancel.clone(),
            port: None,
        },
    );
    let collection_id = collection_id.to_owned();
    let stream = iced::stream::channel(
        64,
        async move |mut out: iced::futures::channel::mpsc::Sender<MocksMsg>| {
            let _stop_when_dropped = cancel.clone().drop_guard();
            let (sender, mut receiver) = tokio::sync::mpsc::channel(EVENTS_BUFFERED);
            let serving = tokio::spawn(server.run(port, sender, cancel));
            while let Some(event) = receiver.recv().await {
                let message = MocksMsg::Event {
                    collection_id: collection_id.clone(),
                    generation,
                    event,
                };
                if out.send(message).await.is_err() {
                    return;
                }
            }
            let _ = serving.await;
        },
    );
    Task::run(stream, Message::Mocks)
}

pub(crate) fn start_automatic(state: &mut AppState) -> Task<Message> {
    let owns_data = state
        .store
        .as_ref()
        .is_some_and(crate::app::store::Store::writable);
    if !owns_data {
        return Task::none();
    }
    let ids: Vec<String> = state
        .mocks
        .iter()
        .filter(|mock| mock.auto_start)
        .map(|mock| mock.collection_id.clone())
        .collect();
    Task::batch(ids.iter().map(|id| start(state, id)))
}

fn on_event(state: &mut AppState, collection_id: String, generation: u64, event: ServeEvent) {
    let panel = &mut state.mock_panel;
    let Some(running) = panel
        .running
        .get_mut(&collection_id)
        .filter(|running| running.generation == generation)
    else {
        return;
    };
    match event {
        ServeEvent::Started { port } => running.port = Some(port),
        ServeEvent::Hit {
            method,
            path,
            matched,
            status,
            ms,
        } => {
            let id = panel.next_number();
            panel.log(Hit {
                id,
                collection_id,
                method,
                path,
                request_id: matched.map(|(request_id, _)| request_id),
                status,
                ms,
            });
        }
        ServeEvent::Stopped => {
            panel.running.remove(&collection_id);
        }
        ServeEvent::Failed(reason) => {
            panel.running.remove(&collection_id);
            panel.errors.insert(collection_id, reason);
        }
    }
}

/// Gives running mocks the collections as they are now, and ends the ones
/// whose collection is gone.
pub(super) fn follow_collections(state: &mut AppState) {
    if !state.mock_panel.take_collections_changed() {
        return;
    }
    super::capture::apply_rules(state);
    let exists = |id: &str| state.collections.iter().any(|c| c.id == id);
    state.mocks.retain(|mock| exists(&mock.collection_id));
    state.mock_panel.errors.retain(|id, _| exists(id));
    if let Some(form) = &state.mock_panel.form
        && !exists(&form.collection_id)
    {
        state.mock_panel.form = None;
    }
    let ids: Vec<String> = state.mock_panel.running.keys().cloned().collect();
    for id in ids {
        match engine_of(state, &id) {
            Some(engine) => {
                if let Some(running) = state.mock_panel.running.get(&id) {
                    running.server.replace(engine);
                }
            }
            None => {
                if let Some(running) = state.mock_panel.running.remove(&id) {
                    running.cancel.cancel();
                }
            }
        }
    }
}

fn base_url(state: &AppState, collection_id: &str) -> Option<String> {
    let mock = mock_of(state, collection_id);
    let port = state.mock_panel.port_of(collection_id, mock)?;
    let options = mock.map(|mock| mock.options.clone()).unwrap_or_default();
    Some(options.base_url(port))
}

fn save_base_url(state: &mut AppState, collection_id: &str, env_id: &str) {
    state.sidebar.context_menu = None;
    let Some(url) = base_url(state, collection_id) else {
        return;
    };
    let Some(env) = state.environments.iter_mut().find(|env| env.id == env_id) else {
        return;
    };
    env.put(BASE_URL_VARIABLE, url.clone());
    let changed = env.clone();
    if state.sidebar.env_editing.as_deref() == Some(env_id) {
        state.sidebar.env_editing = None;
    }
    state.status_message = Some(format!(
        "{{{{{BASE_URL_VARIABLE}}}}} is {url} in {}",
        changed.name
    ));
    state.write(vec![Change::PutEnvironment(changed)]);
}

fn request_from_hit(state: &mut AppState, hit_id: u64) {
    let Some(hit) = state.mock_panel.hits.iter().find(|hit| hit.id == hit_id) else {
        return;
    };
    let hit = hit.clone();
    let Ok(method) = hit.method.parse() else {
        state.status_message = Some(format!("Requests can't use the method {}", hit.method));
        return;
    };
    if !state.collections.iter().any(|c| c.id == hit.collection_id) {
        return;
    }
    let base = mock_of(state, &hit.collection_id)
        .map(|mock| mock.options.base_prefix())
        .unwrap_or_default();
    let (path, query) = hit.path.split_once('?').unwrap_or((&hit.path, ""));
    let path = path
        .strip_prefix(base.as_str())
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
        .unwrap_or(path);
    let siblings = state
        .requests
        .get(&hit.collection_id)
        .map_or(&[][..], Vec::as_slice);
    let order = crate::app::tree::next_request_order(siblings, &hit.collection_id, true);
    let mut request = SavedRequest::new_in_group(
        hit.collection_id.clone(),
        None,
        format!("{} {path}", hit.method),
        order,
    );
    request.method = method;
    request.url = format!("{{{{{BASE_URL_VARIABLE}}}}}{path}");
    request.params = rustman_core::url::parse_query(query)
        .into_iter()
        .map(|(key, value)| KeyValue {
            key,
            value,
            ..KeyValue::new_empty()
        })
        .collect();
    let json = ("Content-Type".to_owned(), "application/json".to_owned());
    request.examples = SavedExample::from_parts(
        "OK",
        200,
        "OK",
        &[json],
        "{}",
        rustman_core::time::now_millis(),
    )
    .into_iter()
    .collect();
    let request_id = request.id.clone();
    super::sidebar::add_request(state, request);
    for known in &mut state.mock_panel.hits {
        if known.is_unknown()
            && (&known.method, &known.path, &known.collection_id)
                == (&hit.method, &hit.path, &hit.collection_id)
        {
            known.request_id = Some(request_id.clone());
        }
    }
}

#[cfg(test)]
mod tests;
