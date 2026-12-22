//! Logs of live connections: event streams as they arrive, and what the
//! list of a log does.

use iced::Task;
use iced::widget::operation::{scroll_to, snap_to_end};
use iced::widget::scrollable::AbsoluteOffset;
use rustman_http::{ReceivedEvent, StreamUpdate};
use tokio_util::sync::CancellationToken;

use crate::app::AppState;
use crate::jobs::JobKind;
use crate::message::{LogMsg, Message, RequestTab, ResponseTab};
use crate::state::message_log::{LiveStream, LogEntry, LogPhase, MessageLog};
use crate::ui::message_log::LIST_ID;

pub(super) fn handle(state: &mut AppState, msg: LogMsg) -> Task<Message> {
    let Some(log) = state.tabs.active_tab_mut().log_mut() else {
        return Task::none();
    };
    match msg {
        LogMsg::FilterEdited(filter) => log.set_filter(filter),
        LogMsg::Paused(is_paused) => log.set_paused(is_paused),
        LogMsg::RowPressed(seq) => log.open(seq),
        LogMsg::DetailClosed => log.open = None,
        LogMsg::DetailEdited(action) => {
            if let Some(open) = &mut log.open
                && !action.is_edit()
            {
                open.detail.perform(action);
            }
        }
        LogMsg::Copied => {
            if let Some(open) = &log.open {
                return iced::clipboard::write(open.copied.clone());
            }
        }
        LogMsg::Scrolled { offset, is_at_end } => {
            log.scrolled(offset, is_at_end);
            return Task::none();
        }
    }
    follow_end(log)
}

/// Keeps the newest row in view, unless the list was scrolled up or paused.
pub(super) fn follow_end(log: &MessageLog) -> Task<Message> {
    if log.is_scrolled_back || log.is_paused {
        Task::none()
    } else {
        snap_to_end(LIST_ID)
    }
}

/// Which list of a log is on screen. A list that comes on screen starts at
/// its top; see [`restore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ShownLog {
    tab_id: String,
    generation: u64,
    is_live: bool,
}

pub(super) fn shown(state: &AppState) -> Option<ShownLog> {
    let covered = state.capture.is_open
        || state
            .flow_editor
            .as_ref()
            .is_some_and(|editor| editor.is_open);
    let tab = state.tabs.active_tab();
    if covered {
        return None;
    }
    if tab.protocol.is_live() {
        let session = tab.live.session.as_ref()?;
        return Some(ShownLog {
            tab_id: tab.id.clone(),
            generation: session.id,
            is_live: false,
        });
    }
    let stream = tab.stream.as_ref()?;
    let is_shown = tab.is_loading || tab.active_response_tab == ResponseTab::Events;
    is_shown.then(|| ShownLog {
        tab_id: tab.id.clone(),
        generation: stream.generation,
        is_live: tab.is_loading,
    })
}

/// Scrolls a list that just came on screen to where its log was left.
pub(super) fn restore(state: &AppState) -> Task<Message> {
    let Some(log) = state.tabs.active_tab().log() else {
        return Task::none();
    };
    if log.is_scrolled_back || log.is_paused {
        let y = log.scroll_offset;
        scroll_to(LIST_ID, AbsoluteOffset { x: 0.0, y })
    } else {
        snap_to_end(LIST_ID)
    }
}

pub(super) fn stream_update(
    state: &mut AppState,
    generation: u64,
    tab_id: &str,
    stop: CancellationToken,
    mut update: StreamUpdate,
) -> Task<Message> {
    let is_active = state.tabs.active_tab().id == tab_id;
    let Some(tab) = state.tabs.get_mut(tab_id) else {
        return Task::none();
    };
    let opened = match &mut update {
        StreamUpdate::Opened { status, reason } => Some((*status, reason.as_str(), None)),
        StreamUpdate::Calling { outbox } => Some((0, "", outbox.take())),
        StreamUpdate::Events(_) | StreamUpdate::Broken(_) => None,
    };
    if let Some((status, reason, outbox)) = opened {
        if tab.jobs.is_current(JobKind::Request, generation) {
            let is_call = status == 0;
            let mut log = MessageLog::default();
            if !tab.is_loading {
                log.phase = LogPhase::Ended;
            }
            if outbox.is_some() {
                tab.active_request_tab = RequestTab::Body;
            }
            tab.stream = Some(LiveStream {
                generation,
                status,
                status_text: if is_call {
                    String::new()
                } else {
                    format!("{status} {reason}").trim_end().to_owned()
                },
                is_call,
                outbox,
                stop,
                log,
            });
            tab.active_response_tab = ResponseTab::Events;
        }
        return Task::none();
    }
    let Some(stream) = tab
        .stream
        .as_mut()
        .filter(|stream| stream.generation == generation)
    else {
        return Task::none();
    };
    match update {
        StreamUpdate::Events(events) => {
            for received in events {
                stream.log.push(entry(received));
            }
        }
        StreamUpdate::Broken(reason) => stream.log.phase = LogPhase::Broken(reason),
        StreamUpdate::Opened { .. } | StreamUpdate::Calling { .. } => {}
    }
    if is_active {
        follow_end(&stream.log)
    } else {
        Task::none()
    }
}

fn entry(received: ReceivedEvent) -> LogEntry {
    LogEntry {
        at_ms: received.at_ms,
        is_sent: false,
        label: received.event.name().to_owned(),
        note: if received.event.id.is_empty() {
            String::new()
        } else {
            format!("id {}", received.event.id)
        },
        text: received.event.data,
    }
}

#[cfg(test)]
mod tests;
