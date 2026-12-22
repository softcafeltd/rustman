use iced::Task;
use iced::futures::{SinkExt as _, Stream, channel::mpsc};
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::protocol_options::SocketIoOptions;
use rustman_core::template::substitute;
use rustman_core::time::now_millis;
use rustman_http::socketio::{self, Emit, SocketIoEvent};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::{json_of, note_sent};
use crate::app::AppState;
use crate::message::{AppMsg, LiveEvent, Message, SocketIoEdit};
use crate::state::live::LiveHandle;
use crate::state::message_log::LogEntry;

const BACKLOG: usize = 64;

pub(super) fn edit(state: &mut AppState, edit: SocketIoEdit) -> Task<Message> {
    if matches!(edit, SocketIoEdit::Emitted) {
        return emit(state);
    }
    let tab = state.tabs.active_tab_mut();
    let options = &mut tab.protocol_options.socket_io;
    let before = options.clone();
    match edit {
        SocketIoEdit::Namespace(typed) => options.namespace = typed,
        SocketIoEdit::Listen(typed) => options.listen = typed,
        SocketIoEdit::EventName(typed) => options.emit_event = typed,
        SocketIoEdit::Auth(action) => {
            tab.live.auth.perform(action);
            options.auth = tab.live.auth.text();
        }
        SocketIoEdit::Args(action) => {
            tab.live.args.perform(action);
            options.emit_args = tab.live.args.text();
        }
        SocketIoEdit::WantsAck(wants) => tab.live.wants_ack = wants,
        SocketIoEdit::Emitted => {}
    }
    if *options != before {
        tab.modified = true;
        tab.live.problem = None;
    }
    Task::none()
}

pub(super) fn open(
    address: String,
    options: &SocketIoOptions,
    env: Option<&AppEnvironment>,
    stop: CancellationToken,
) -> Result<impl Stream<Item = LiveEvent> + Send + 'static, String> {
    let namespace = substitute(&options.namespace, env);
    let auth = json_of(&options.auth, env, "Auth")?;
    Ok(iced::stream::channel(
        BACKLOG,
        async move |mut output: mpsc::Sender<LiveEvent>| {
            let connected = tokio::select! {
                () = stop.cancelled() => return,
                connected = socketio::connect(&address, &namespace, auth.as_ref()) => connected,
            };
            let mut events = match connected {
                Ok((handle, events)) => {
                    let opened = LiveEvent::Opened(LiveHandle::SocketIo(handle));
                    let _ = output.send(opened).await;
                    events
                }
                Err(reason) => {
                    let _ = output.send(LiveEvent::Failed(reason)).await;
                    return;
                }
            };
            loop {
                let event = tokio::select! {
                    () = stop.cancelled() => return,
                    event = events.recv() => event,
                };
                let Some(event) = event else { return };
                if output.send(shown(event)).await.is_err() {
                    return;
                }
            }
        },
    ))
}

fn shown(event: SocketIoEvent) -> LiveEvent {
    let entry = |label: String, text: String, note: String| LogEntry {
        at_ms: now_millis(),
        is_sent: false,
        label,
        text,
        note,
    };
    match event {
        SocketIoEvent::Event { name, args } => {
            LiveEvent::Received(entry(name, text_of(args), String::new()))
        }
        SocketIoEvent::Ack { id, args } => LiveEvent::Answered(entry(
            "Acknowledged".to_owned(),
            text_of(args),
            format!("#{id}"),
        )),
        SocketIoEvent::BinarySkipped => LiveEvent::Answered(entry(
            "Binary".to_owned(),
            "A message with binary attachments arrived. Rustman can't show those.".to_owned(),
            String::new(),
        )),
        SocketIoEvent::Closed(reason) => LiveEvent::Closed(reason),
    }
}

/// One argument as itself, several as a JSON array.
fn text_of(mut args: Vec<Value>) -> String {
    match args.len() {
        0 => String::new(),
        1 => match args.remove(0) {
            Value::String(text) => text,
            other => other.to_string(),
        },
        _ => Value::Array(args).to_string(),
    }
}

fn emit(state: &mut AppState) -> Task<Message> {
    let env = state.effective_env();
    let tab = state.tabs.active_tab_mut();
    let options = &tab.protocol_options.socket_io;
    let name = substitute(&options.emit_event, env.as_ref())
        .trim()
        .to_owned();
    if name.is_empty() {
        tab.live.problem = Some("Name the event to send.".to_owned());
        return Task::none();
    }
    let args = match json_of(&options.emit_args, env.as_ref(), "Arguments") {
        Ok(Some(Value::Array(args))) => args,
        Ok(one) => one.into_iter().collect(),
        Err(problem) => {
            tab.live.problem = Some(problem);
            return Task::none();
        }
    };
    let wants_ack = tab.live.wants_ack;
    let Some((session, handle)) = tab.live.session.as_mut().and_then(|session| {
        let Some(LiveHandle::SocketIo(handle)) = session.handle.clone() else {
            return None;
        };
        Some((session, handle))
    }) else {
        tab.live.problem = Some("Connect first.".to_owned());
        return Task::none();
    };
    let ack = wants_ack.then(|| {
        session.acks += 1;
        session.acks
    });
    tab.live.problem = None;
    let note = ack.map(|id| format!("#{id}")).unwrap_or_default();
    let noted = note_sent(tab, name.clone(), text_of(args.clone()), note);
    let sent = Task::perform(
        async move { handle.emit(Emit { name, args, ack }).await },
        |_| Message::App(AppMsg::Noop),
    );
    Task::batch([noted, sent])
}
