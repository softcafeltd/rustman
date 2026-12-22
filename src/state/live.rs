//! A tab's connection that stays open and talks both ways.

use std::sync::atomic::{AtomicU64, Ordering};

use iced::widget::text_editor;
use rustman_core::domain::protocol_options::ProtocolOptions;
use rustman_http::mqtt::MqttHandle;
use rustman_http::socketio::SocketIoHandle;
use tokio_util::sync::CancellationToken;

use crate::state::message_log::{LogPhase, MessageLog};

#[derive(Debug, Clone)]
pub enum LiveHandle {
    SocketIo(SocketIoHandle),
    Mqtt(MqttHandle),
}

pub struct LiveSession {
    pub id: u64,
    pub log: MessageLog,
    pub stop: CancellationToken,
    /// Until the connection is up, and after it ended, there is none.
    pub handle: Option<LiveHandle>,
    /// Acknowledgements asked for so far.
    pub acks: u64,
}

impl LiveSession {
    pub fn connecting() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            log: MessageLog::in_phase(LogPhase::Connecting),
            stop: CancellationToken::new(),
            handle: None,
            acks: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        matches!(self.log.phase, LogPhase::Connecting | LogPhase::Live)
    }

    pub fn end(&mut self, phase: LogPhase) {
        self.stop.cancel();
        self.handle = None;
        self.log.phase = phase;
    }
}

impl Drop for LiveSession {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// The multi-line fields of [`ProtocolOptions`] as the editors show them, and
/// the running session.
#[derive(Default)]
pub struct LivePanel {
    pub auth: text_editor::Content,
    pub args: text_editor::Content,
    pub wants_ack: bool,
    pub will: text_editor::Content,
    pub payload: text_editor::Content,
    /// Why the last Connect or Emit did nothing.
    pub problem: Option<String>,
    pub session: Option<LiveSession>,
}

impl LivePanel {
    pub fn of(options: &ProtocolOptions) -> Self {
        let mqtt = &options.mqtt;
        let will = mqtt.will.as_ref().map_or("", |will| &will.payload);
        Self {
            auth: text_editor::Content::with_text(&options.socket_io.auth),
            args: text_editor::Content::with_text(&options.socket_io.emit_args),
            will: text_editor::Content::with_text(will),
            payload: text_editor::Content::with_text(&mqtt.publish.payload),
            ..Self::default()
        }
    }

    pub fn is_open(&self) -> bool {
        self.session.as_ref().is_some_and(LiveSession::is_open)
    }
}
