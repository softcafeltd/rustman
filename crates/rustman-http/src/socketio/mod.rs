//! Socket.IO v4 over a WebSocket.

mod packet;

use std::time::Duration;

use packet::{Frame, Packet};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout, timeout_at};

use crate::websocket::{self, WsEvent, WsHandle};

const EVENT_BUFFER: usize = 256;
const OUTGOING_BUFFER: usize = 64;
const HANDSHAKE_PATIENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq)]
pub enum SocketIoEvent {
    Event {
        name: String,
        args: Vec<Value>,
    },
    Ack {
        id: u64,
        args: Vec<Value>,
    },
    /// A message with binary attachments, which are not read.
    BinarySkipped,
    /// The session is over, with why when it wasn't asked for.
    Closed(Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Emit {
    pub name: String,
    pub args: Vec<Value>,
    /// Asks the server for an acknowledgement, which comes back as
    /// [`SocketIoEvent::Ack`] with this id.
    pub ack: Option<u64>,
}

/// The sending half of a session. The session ends when it is dropped.
#[derive(Debug, Clone)]
pub struct SocketIoHandle {
    outgoing: mpsc::Sender<Emit>,
}

impl SocketIoHandle {
    /// `false` when the session is over.
    pub async fn emit(&self, emit: Emit) -> bool {
        self.outgoing.send(emit).await.is_ok()
    }
}

/// `address` as the WebSocket address of a Socket.IO server. A path of its
/// own replaces the usual `/socket.io/`.
pub fn endpoint(address: &str) -> Result<String, String> {
    let mut url =
        reqwest::Url::parse(address).map_err(|e| format!("Invalid address {address}: {e}"))?;
    let scheme = match url.scheme() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        other => return Err(format!("Socket.IO can't use {other}:// addresses")),
    };
    url.set_scheme(scheme)
        .map_err(|()| format!("Invalid address {address}"))?;
    if url.path() == "/" {
        url.set_path("/socket.io/");
    }
    url.set_fragment(None);
    url.query_pairs_mut()
        .append_pair("EIO", "4")
        .append_pair("transport", "websocket");
    Ok(url.into())
}

/// `namespace` as Socket.IO writes it: with a leading slash.
fn full_namespace(namespace: &str) -> String {
    format!("/{}", namespace.trim().trim_start_matches('/'))
}

/// Opens a session in `namespace`, handing the server `auth`.
pub async fn connect(
    address: &str,
    namespace: &str,
    auth: Option<&Value>,
) -> Result<(SocketIoHandle, mpsc::Receiver<SocketIoEvent>), String> {
    let url = endpoint(address)?;
    let namespace = full_namespace(namespace);
    let handshake = async {
        let (socket, mut frames) = websocket::connect(url).await?;
        let silence = shake_hands(&socket, &mut frames, &namespace, auth).await?;
        Ok::<_, String>((socket, frames, silence))
    };
    let (socket, frames, silence) = timeout(HANDSHAKE_PATIENCE, handshake)
        .await
        .map_err(|_| "The server didn't answer as a Socket.IO server".to_owned())??;
    let (events, received) = mpsc::channel(EVENT_BUFFER);
    let (outgoing, to_send) = mpsc::channel(OUTGOING_BUFFER);
    tokio::spawn(run(Session {
        socket,
        frames,
        namespace,
        silence,
        events,
        to_send,
    }));
    Ok((SocketIoHandle { outgoing }, received))
}

/// Returns how long the server may stay silent before it counts as gone.
async fn shake_hands(
    socket: &WsHandle,
    frames: &mut mpsc::Receiver<WsEvent>,
    namespace: &str,
    auth: Option<&Value>,
) -> Result<Duration, String> {
    let mut silence = None;
    while let Some(event) = frames.recv().await {
        let WsEvent::Text(text) = event else {
            if matches!(event, WsEvent::Disconnected) {
                break;
            }
            continue;
        };
        match packet::decode(&text, namespace) {
            Frame::Open { silence_ms } => {
                silence = Some(Duration::from_millis(silence_ms));
                socket.send_text(packet::connect(namespace, auth)).await;
            }
            Frame::Ping => socket.send_text(packet::PONG.to_owned()).await,
            Frame::Packet(Packet::Connected { .. }) => {
                return silence.ok_or_else(|| "Unexpected answer from the server".to_owned());
            }
            Frame::Packet(Packet::Refused { reason }) => {
                return Err(format!("The server refused the connection: {reason}"));
            }
            Frame::Close => break,
            Frame::Packet(_) | Frame::Other => {}
        }
    }
    Err("The server closed the connection".to_owned())
}

struct Session {
    socket: WsHandle,
    frames: mpsc::Receiver<WsEvent>,
    namespace: String,
    silence: Duration,
    events: mpsc::Sender<SocketIoEvent>,
    to_send: mpsc::Receiver<Emit>,
}

async fn run(mut session: Session) {
    let reason = exchange(&mut session).await;
    let _ = session.events.send(SocketIoEvent::Closed(reason)).await;
}

async fn exchange(session: &mut Session) -> Option<String> {
    let Session {
        socket,
        frames,
        namespace,
        silence,
        events,
        to_send,
    } = session;
    let mut deadline = deadline_after(*silence);
    loop {
        let event = tokio::select! {
            emit = to_send.recv() => {
                let Some(Emit { name, args, ack }) = emit else {
                    socket.send_text(packet::disconnect(namespace)).await;
                    return None;
                };
                socket.send_text(packet::event(namespace, ack, &name, args)).await;
                continue;
            }
            event = timeout_at(deadline, frames.recv()) => event,
        };
        let text = match event {
            Err(_) => return Some("The server stopped answering".to_owned()),
            Ok(Some(WsEvent::Text(text))) => text,
            Ok(None | Some(WsEvent::Disconnected)) => {
                return Some("The server closed the connection".to_owned());
            }
            Ok(Some(WsEvent::Connected | WsEvent::Binary(_))) => continue,
        };
        deadline = deadline_after(*silence);
        let happened = match packet::decode(&text, namespace) {
            Frame::Ping => {
                socket.send_text(packet::PONG.to_owned()).await;
                continue;
            }
            Frame::Close | Frame::Packet(Packet::Disconnected) => {
                return Some("The server ended the session".to_owned());
            }
            Frame::Packet(Packet::Event { mut args, .. }) => SocketIoEvent::Event {
                name: match args.remove(0) {
                    Value::String(name) => name,
                    other => other.to_string(),
                },
                args,
            },
            Frame::Packet(Packet::Ack { id, args }) => SocketIoEvent::Ack { id, args },
            Frame::Packet(Packet::Binary) => SocketIoEvent::BinarySkipped,
            Frame::Open { .. }
            | Frame::Packet(Packet::Connected { .. } | Packet::Refused { .. })
            | Frame::Other => continue,
        };
        if events.send(happened).await.is_err() {
            return None;
        }
    }
}

/// A silence too long to add to now is as good as none.
fn deadline_after(silence: Duration) -> Instant {
    const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);
    Instant::now() + silence.min(LONGEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_becomes_the_socket_io_endpoint() {
        let cases = [
            (
                "http://h:1",
                "ws://h:1/socket.io/?EIO=4&transport=websocket",
            ),
            ("wss://h/", "wss://h/socket.io/?EIO=4&transport=websocket"),
            (
                "https://h/live/?room=1#x",
                "wss://h/live/?room=1&EIO=4&transport=websocket",
            ),
        ];
        for (address, expected) in cases {
            assert_eq!(endpoint(address).unwrap(), expected);
        }
        assert!(endpoint("ftp://h").is_err() && endpoint("").is_err());
        assert_eq!(full_namespace(""), "/");
        assert_eq!(full_namespace("admin"), "/admin");
    }
}
