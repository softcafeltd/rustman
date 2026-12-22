use std::sync::Arc;

use iced::Task;
use rustman_core::capture::Capture;
use rustman_core::example::{SavedExample, push_example};
use rustman_core::mock::{Incoming, MockOptions, RouteTable, Routed};
use rustman_core::store::Change;
use rustman_core::url::parse_query;
use rustman_http::captured_response;

use crate::app::AppState;
use crate::message::{CaptureMsg, Message, RequestMsg};
use crate::state::capture::{CaptureMenu, CaptureUse, ExampleTarget};
use crate::state::tabs::RequestTabState;

/// Leading path segments a saved request may keep in its base URL.
const BASE_SEGMENTS: usize = 3;

/// Decodes the bodies of capture `id`, then uses it for `purpose`.
pub(super) fn decode(state: &mut AppState, id: u64, purpose: CaptureUse) -> Task<Message> {
    state.capture.menu = None;
    let Some(raw) = state.capture.buffer.get(id).cloned() else {
        return Task::none();
    };
    let decoding = async move {
        let readable = Arc::new(rustman_http::decoded_capture(&raw).await);
        (raw, readable)
    };
    Task::perform(decoding, move |(raw, readable)| {
        Message::Capture(CaptureMsg::Decoded {
            raw,
            readable,
            purpose: purpose.clone(),
        })
    })
}

/// `readable` is `raw` with its bodies decoded.
pub(super) fn open(
    state: &mut AppState,
    raw: &Capture,
    readable: &Capture,
    purpose: CaptureUse,
) -> Task<Message> {
    if let CaptureUse::Example(target) = purpose {
        let saved = save_example(state, readable, &target);
        state.status_message = Some(match saved {
            Ok(name) => format!("Saved \"{name}\" as an example of {}", target.label),
            Err(e) => format!("Example not saved: {e}"),
        });
        return Task::none();
    }
    if purpose == CaptureUse::Replay && raw.request_body.is_cut() {
        state.status_message = Some(
            "Not sent: only the start of this request's body was recorded, so it can't be repeated"
                .to_owned(),
        );
        return Task::none();
    }
    let Some(request) = raw.to_request("") else {
        state.status_message = Some(format!("Requests can't use the method {}", raw.method));
        return Task::none();
    };
    let title = request.name.clone();
    let mut tab = RequestTabState::from_saved(&request);
    tab.saved_as = None;
    tab.modified = true;
    let tab_id = tab.id.clone();
    state.tabs.tabs.push(tab);
    state.tabs.active = state.tabs.tabs.len() - 1;
    state.tabs.reveal_active();
    state.capture.is_open = false;
    if raw.request_body.is_cut() {
        state.status_message =
            Some("Only the start of this request's body was recorded".to_owned());
    }
    let shown = if raw.finished {
        super::super::app_msg::show_response(state, captured_response(readable))
    } else {
        Task::none()
    };
    match purpose {
        CaptureUse::Replay => Task::batch([
            shown,
            super::super::update(state, Message::Request(RequestMsg::Send)),
        ]),
        CaptureUse::Collection => {
            let asked = super::super::save_dialog::save_as(state);
            if let Some(dialog) = &mut state.save_dialog
                && dialog.tab_id == tab_id
            {
                dialog.name = title;
            }
            Task::batch([shown, asked])
        }
        CaptureUse::Tab | CaptureUse::Example(_) => shown,
    }
}

/// Opens the menu of saved requests that answer the same call.
pub(super) fn list_examples(state: &mut AppState, id: u64) {
    let Some(capture) = state.capture.buffer.get(id).cloned() else {
        return;
    };
    let targets = example_targets(state, &capture);
    if targets.is_empty() {
        state.status_message =
            Some("No saved request makes this call. Save it to a collection first.".to_owned());
        return;
    }
    state.capture.menu = Some(CaptureMenu::Examples(targets));
}

/// The request of each collection that makes the call `capture` recorded.
/// The start of the path may be part of a base URL variable, so it is left
/// off step by step until a request matches.
fn example_targets(state: &AppState, capture: &Capture) -> Vec<ExampleTarget> {
    let target = capture.target();
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let longest_base = BASE_SEGMENTS.min(segments.len().saturating_sub(1));
    state
        .collections
        .iter()
        .filter_map(|collection| {
            let tree = crate::app::tree::collection_from_state(state, collection);
            let table = RouteTable::new(tree.all_requests(), &MockOptions::default());
            (0..=longest_base).find_map(|skipped| {
                let call = Incoming {
                    method: capture.method.clone(),
                    path: format!("/{}", segments[skipped..].join("/")),
                    query: parse_query(query),
                    headers: capture.request_headers.clone(),
                    body: Vec::new(),
                };
                match table.route(&call) {
                    Routed::To { route, .. } => Some(ExampleTarget {
                        collection_id: collection.id.clone(),
                        request_id: route.request_id.clone(),
                        label: format!("{} in {}", route.name, collection.name),
                    }),
                    Routed::Nowhere { .. } => None,
                }
            })
        })
        .collect()
}

/// Adds the answer to the saved request and to the tab it is open in, and
/// returns the example's name.
fn save_example(
    state: &mut AppState,
    capture: &Capture,
    target: &ExampleTarget,
) -> Result<String, String> {
    if capture.response_body.is_cut() {
        return Err("only the start of its body was recorded".to_owned());
    }
    let response = captured_response(capture);
    if let Some(error) = response.error {
        return Err(error);
    }
    if response.is_binary {
        return Err("only text answers can be examples".to_owned());
    }
    let name = format!("{} {}", response.status, response.status_text);
    let name = name.trim().to_owned();
    let example = SavedExample::from_parts(
        &name,
        response.status,
        &response.status_text,
        &capture.response_headers,
        &response.body,
        capture.started_at,
    )
    .map_err(|e| e.to_string())?;
    let request = state
        .requests
        .get_mut(&target.collection_id)
        .into_iter()
        .flatten()
        .find(|request| request.id == target.request_id)
        .ok_or("the request was deleted")?;
    push_example(&mut request.examples, example.clone()).map_err(|e| e.to_string())?;
    let changed = Box::new(request.clone());
    state.write(vec![Change::PutRequest(changed)]);
    for tab in &mut state.tabs.tabs {
        let is_target = tab
            .saved_as
            .as_ref()
            .is_some_and(|(_, id)| *id == target.request_id);
        if is_target {
            let _ = push_example(&mut tab.examples, example.clone());
        }
    }
    Ok(name)
}
