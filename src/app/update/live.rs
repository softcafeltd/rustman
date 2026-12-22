//! Connections that stay open: opening and closing them, what they bring,
//! and what is sent on them.

mod mqtt;
mod socket_io;

use iced::Task;
use iced::futures::Stream;
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::protocol::Protocol;
use rustman_core::template::{resolve_url, substitute};
use serde_json::Value;

use crate::app::AppState;
use crate::message::{LiveEvent, LiveMsg, Message};
use crate::state::live::LiveSession;
use crate::state::message_log::{LogEntry, LogPhase};
use crate::state::tabs::RequestTabState;

pub(super) fn handle(state: &mut AppState, msg: LiveMsg) -> Task<Message> {
    match msg {
        LiveMsg::Connected => connect(state),
        LiveMsg::Disconnected => {
            if let Some(session) = &mut state.tabs.active_tab_mut().live.session
                && session.is_open()
            {
                session.end(LogPhase::Stopped);
            }
            Task::none()
        }
        LiveMsg::Happened {
            tab_id,
            session,
            event,
        } => happened(state, &tab_id, session, event),
        LiveMsg::SocketIo(edit) => socket_io::edit(state, edit),
        LiveMsg::Mqtt(edit) => mqtt::edit(state, edit),
    }
}

pub(super) fn connect(state: &mut AppState) -> Task<Message> {
    let env = state.effective_env();
    let client = state.network.client_options(state.tls_options);
    let tab = state.tabs.active_tab_mut();
    if tab.live.is_open() {
        return Task::none();
    }
    let address = if tab.protocol == Protocol::Mqtt {
        substitute(&tab.url, env.as_ref()).trim().to_owned()
    } else {
        resolve_url(&tab.url, env.as_ref())
    };
    if address.is_empty() {
        tab.live.problem = Some("Type the server's address first.".to_owned());
        return Task::none();
    }
    let session = LiveSession::connecting();
    let stop = session.stop.clone();
    let opened = match tab.effective_protocol() {
        Protocol::SocketIo => {
            socket_io::open(address, &tab.protocol_options.socket_io, env.as_ref(), stop)
                .map(|events| run(tab, session.id, events))
        }
        Protocol::Mqtt => client
            .and_then(|client| {
                let options = &tab.protocol_options.mqtt;
                mqtt::open(address, options, env.as_ref(), client, stop)
            })
            .map(|events| run(tab, session.id, events)),
        Protocol::Http | Protocol::WebSocket | Protocol::Grpc => {
            return Task::none();
        }
    };
    match opened {
        Ok(task) => {
            tab.live.problem = None;
            tab.live.session = Some(session);
            task
        }
        Err(problem) => {
            tab.live.problem = Some(problem);
            Task::none()
        }
    }
}

fn run(
    tab: &RequestTabState,
    session: u64,
    events: impl Stream<Item = LiveEvent> + Send + 'static,
) -> Task<Message> {
    let tab_id = tab.id.clone();
    Task::run(events, move |event| {
        Message::Live(LiveMsg::Happened {
            tab_id: tab_id.clone(),
            session,
            event,
        })
    })
}

fn happened(state: &mut AppState, tab_id: &str, id: u64, event: LiveEvent) -> Task<Message> {
    let is_active = state.tabs.active_tab().id == tab_id;
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    let Some(session) = tab
        .live
        .session
        .as_mut()
        .filter(|session| session.id == id && session.is_open())
    else {
        return Task::none();
    };
    match event {
        LiveEvent::Opened(handle) => {
            session.handle = Some(handle);
            session.log.phase = LogPhase::Live;
        }
        LiveEvent::Failed(reason) => session.end(LogPhase::Failed(reason)),
        LiveEvent::Received(entry) => {
            if tab.protocol_options.socket_io.shows(&entry.label) {
                session.log.push(entry);
            }
        }
        LiveEvent::Answered(entry) => session.log.push(entry),
        LiveEvent::Closed(Some(reason)) => session.end(LogPhase::Broken(reason)),
        LiveEvent::Closed(None) => session.end(LogPhase::Ended),
    }
    if is_active {
        super::message_log::follow_end(&session.log)
    } else {
        Task::none()
    }
}

/// Adds what was sent to the log.
fn note_sent(
    tab: &mut RequestTabState,
    label: String,
    text: String,
    note: String,
) -> Task<Message> {
    let Some(session) = &mut tab.live.session else {
        return Task::none();
    };
    session.log.push(LogEntry {
        at_ms: rustman_core::time::now_millis(),
        is_sent: true,
        label,
        text,
        note,
    });
    super::message_log::follow_end(&session.log)
}

/// `text` with its variables filled in, read as JSON; `None` when empty.
fn json_of(text: &str, env: Option<&AppEnvironment>, what: &str) -> Result<Option<Value>, String> {
    let text = substitute(text, env);
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("{what} must be JSON: {e}"))
}

#[cfg(test)]
mod tests;
