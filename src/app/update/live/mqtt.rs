use iced::Task;
use iced::futures::{SinkExt as _, Stream, channel::mpsc};
use iced::widget::text_editor;
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::mqtt::{MqttMessage, MqttOptions, MqttSubscription, Qos};
use rustman_core::template::substitute;
use rustman_core::time::now_millis;
use rustman_http::ClientOptions;
use rustman_http::mqtt::{self, MqttCommand, MqttEvent, MqttHandle, check_filter, check_topic};
use tokio_util::sync::CancellationToken;

use super::note_sent;
use crate::app::AppState;
use crate::message::{AppMsg, LiveEvent, Message, MessageEdit, MqttEdit};
use crate::state::live::LiveHandle;
use crate::state::message_log::LogEntry;
use crate::state::tabs::{RequestTabState, WsMessage};

const BACKLOG: usize = 256;

pub(super) fn edit(state: &mut AppState, edit: MqttEdit) -> Task<Message> {
    let env = state.effective_env();
    let tab = state.tabs.active_tab_mut();
    let done = match edit {
        MqttEdit::Published => return publish(tab, env.as_ref()),
        MqttEdit::SubscriptionToggled(index) => {
            let subscriptions = &mut tab.protocol_options.mqtt.subscriptions;
            let Some(subscription) = subscriptions.get_mut(index) else {
                return Task::none();
            };
            subscription.enabled = !subscription.enabled;
            tab.modified = true;
            return follow_subscription(tab, index, env.as_ref());
        }
        MqttEdit::SubscriptionSubmitted(index) => {
            let subscriptions = &mut tab.protocol_options.mqtt.subscriptions;
            let Some(subscription) = subscriptions.get_mut(index) else {
                return Task::none();
            };
            subscription.enabled = true;
            tab.modified = true;
            return follow_subscription(tab, index, env.as_ref());
        }
        MqttEdit::SubscriptionRemoved(index) => {
            let subscriptions = &mut tab.protocol_options.mqtt.subscriptions;
            let Some(subscription) = subscriptions.get_mut(index) else {
                return Task::none();
            };
            let was_enabled = std::mem::take(&mut subscription.enabled);
            let task = if was_enabled {
                follow_subscription(tab, index, env.as_ref())
            } else {
                Task::none()
            };
            tab.protocol_options.mqtt.subscriptions.remove(index);
            tab.modified = true;
            tab.live.problem = None;
            return task;
        }
        settings => change(tab, settings),
    };
    if done {
        tab.modified = true;
        tab.live.problem = None;
    }
    Task::none()
}

/// Whether `edit` changed anything that is saved.
fn change(tab: &mut RequestTabState, edit: MqttEdit) -> bool {
    let is_connected = tab.live.is_open();
    let options = &mut tab.protocol_options.mqtt;
    let before = options.clone();
    match edit {
        MqttEdit::VersionSelected(version) => options.version = version,
        MqttEdit::ClientId(typed) => options.client_id = typed,
        MqttEdit::Username(typed) => options.username = typed,
        MqttEdit::Password(typed) => options.password = typed,
        MqttEdit::CleanSession(is_clean) => options.clean_session = is_clean,
        MqttEdit::KeepAlive(typed) => {
            let typed = typed.trim();
            if typed.is_empty() {
                options.keep_alive = 0;
            } else if let Ok(seconds) = typed.parse() {
                options.keep_alive = seconds;
            }
        }
        MqttEdit::WillToggled(is_on) => {
            options.will = is_on.then(MqttMessage::default);
            tab.live.will = text_editor::Content::new();
        }
        MqttEdit::Will(edit) => {
            if let Some(will) = &mut options.will {
                change_message(will, &mut tab.live.will, edit);
            }
        }
        MqttEdit::SubscriptionAdded => options.subscriptions.push(MqttSubscription {
            enabled: !is_connected,
            ..MqttSubscription::default()
        }),
        MqttEdit::SubscriptionFilter(index, typed) => {
            if let Some(subscription) = options.subscriptions.get_mut(index) {
                subscription.filter = typed;
            }
        }
        MqttEdit::SubscriptionQos(index, qos) => {
            if let Some(subscription) = options.subscriptions.get_mut(index) {
                subscription.qos = qos;
            }
        }
        MqttEdit::Publish(edit) => {
            change_message(&mut options.publish, &mut tab.live.payload, edit);
        }
        MqttEdit::SubscriptionToggled(_)
        | MqttEdit::SubscriptionSubmitted(_)
        | MqttEdit::SubscriptionRemoved(_)
        | MqttEdit::Published => {}
    }
    *options != before
}

fn change_message(
    message: &mut MqttMessage,
    payload: &mut text_editor::Content,
    edit: MessageEdit,
) {
    match edit {
        MessageEdit::Topic(typed) => message.topic = typed,
        MessageEdit::Payload(action) => {
            payload.perform(action);
            message.payload = payload.text();
        }
        MessageEdit::FormatSelected(format) => message.format = format,
        MessageEdit::QosSelected(qos) => message.qos = qos,
        MessageEdit::Retain(retain) => message.retain = retain,
    }
}

fn handle_of(tab: &RequestTabState) -> Option<MqttHandle> {
    match &tab.live.session.as_ref()?.handle {
        Some(LiveHandle::Mqtt(handle)) => Some(handle.clone()),
        _ => None,
    }
}

fn send(handle: MqttHandle, command: MqttCommand) -> Task<Message> {
    Task::perform(async move { handle.send(command).await }, |_| {
        Message::App(AppMsg::Noop)
    })
}

/// Tells a connected broker about a subscription that was switched.
fn follow_subscription(
    tab: &mut RequestTabState,
    index: usize,
    env: Option<&AppEnvironment>,
) -> Task<Message> {
    let Some(subscription) = tab.protocol_options.mqtt.subscriptions.get(index) else {
        return Task::none();
    };
    let Some(handle) = handle_of(tab) else {
        return Task::none();
    };
    let filter = substitute(&subscription.filter, env);
    if let Err(problem) = check_filter(&filter) {
        tab.live.problem = Some(problem);
        return Task::none();
    }
    tab.live.problem = None;
    let command = if subscription.enabled {
        MqttCommand::Subscribe {
            filter,
            qos: subscription.qos,
        }
    } else {
        MqttCommand::Unsubscribe { filter }
    };
    send(handle, command)
}

fn publish(tab: &mut RequestTabState, env: Option<&AppEnvironment>) -> Task<Message> {
    let draft = &tab.protocol_options.mqtt.publish;
    let topic = substitute(&draft.topic, env);
    let (qos, retain) = (draft.qos, draft.retain);
    let payload = check_topic(&topic).and_then(|()| {
        let payload = substitute(&draft.payload, env);
        draft.format.encode(&payload)
    });
    let payload = match payload {
        Ok(payload) => payload,
        Err(problem) => {
            tab.live.problem = Some(problem);
            return Task::none();
        }
    };
    let Some(handle) = handle_of(tab) else {
        tab.live.problem = Some("Connect first.".to_owned());
        return Task::none();
    };
    tab.live.problem = None;
    let noted = note_sent(
        tab,
        topic.clone(),
        readable(payload.clone()),
        delivery(qos, retain),
    );
    let sent = send(
        handle,
        MqttCommand::Publish {
            topic,
            payload,
            qos,
            retain,
        },
    );
    Task::batch([noted, sent])
}

pub(super) fn open(
    address: String,
    options: &MqttOptions,
    env: Option<&AppEnvironment>,
    client: ClientOptions,
    stop: CancellationToken,
) -> Result<impl Stream<Item = LiveEvent> + Send + 'static, String> {
    let mut options = options.map_text(|text| substitute(text, env));
    options
        .subscriptions
        .retain(|subscription| subscription.enabled && !subscription.filter.is_empty());
    for subscription in &options.subscriptions {
        check_filter(&subscription.filter)?;
    }
    Ok(iced::stream::channel(
        BACKLOG,
        async move |mut output: mpsc::Sender<LiveEvent>| {
            let connected = tokio::select! {
                () = stop.cancelled() => return,
                connected = mqtt::connect(&address, options, &client) => connected,
            };
            let mut events = match connected {
                Ok((handle, events)) => {
                    let opened = LiveEvent::Opened(LiveHandle::Mqtt(handle));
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

fn shown(event: MqttEvent) -> LiveEvent {
    let entry = |label, text, note| LogEntry {
        at_ms: now_millis(),
        is_sent: false,
        label,
        text,
        note,
    };
    match event {
        MqttEvent::Message {
            topic,
            payload,
            qos,
            retain,
        } => LiveEvent::Received(entry(topic, readable(payload), delivery(qos, retain))),
        MqttEvent::Subscribed {
            filter,
            granted: Some(qos),
        } => LiveEvent::Answered(entry(filter, "Subscribed".to_owned(), qos.to_string())),
        MqttEvent::Subscribed {
            filter,
            granted: None,
        } => LiveEvent::Answered(entry(
            filter,
            "The broker refused this subscription.".to_owned(),
            String::new(),
        )),
        MqttEvent::Closed(reason) => LiveEvent::Closed(reason),
    }
}

fn delivery(qos: Qos, retain: bool) -> String {
    if retain {
        format!("{qos}, retained")
    } else {
        qos.to_string()
    }
}

/// Text as it is; anything else as its size and first bytes.
fn readable(payload: Vec<u8>) -> String {
    String::from_utf8(payload).unwrap_or_else(|e| WsMessage::binary(e.as_bytes()).text)
}
