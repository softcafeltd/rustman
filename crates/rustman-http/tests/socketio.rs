//! Socket.IO sessions against a minimal Engine.IO server.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rustman_http::socketio::{Emit, SocketIoEvent, connect};
use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::Receiver;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::{WebSocketStream, accept_hdr_async};

const PATIENCE: Duration = Duration::from_secs(10);

struct Server {
    socket: WebSocketStream<TcpStream>,
    target: String,
}

impl Server {
    async fn accept(listener: TcpListener, open: &str) -> Self {
        let (stream, _) = listener.accept().await.unwrap();
        let mut target = String::new();
        #[allow(clippy::result_large_err)]
        let note = |request: &Request, response: Response| {
            target = request.uri().to_string();
            Ok(response)
        };
        let socket = accept_hdr_async(stream, note).await.unwrap();
        let mut server = Self { socket, target };
        server.say(&format!("0{open}")).await;
        server
    }

    async fn say(&mut self, text: &str) {
        self.socket.send(Message::Text(text.into())).await.unwrap();
    }

    async fn hear(&mut self) -> String {
        match timeout(PATIENCE, self.socket.next()).await.unwrap() {
            Some(Ok(Message::Text(text))) => text.as_str().to_owned(),
            other => panic!("expected text, got {other:?}"),
        }
    }
}

async fn listen() -> (String, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    (
        format!("http://{}", listener.local_addr().unwrap()),
        listener,
    )
}

async fn next(events: &mut Receiver<SocketIoEvent>) -> SocketIoEvent {
    timeout(PATIENCE, events.recv()).await.unwrap().unwrap()
}

const OPEN: &str = r#"{"sid":"e","upgrades":[],"pingInterval":25000,"pingTimeout":20000}"#;

#[tokio::test]
async fn a_session_connects_receives_and_emits_with_an_acknowledgement() {
    let (address, listener) = listen().await;
    let server = tokio::spawn(async move {
        let mut server = Server::accept(listener, OPEN).await;
        assert_eq!(server.target, "/socket.io/?EIO=4&transport=websocket");
        assert_eq!(server.hear().await, r#"40/chat,{"token":"t"}"#);
        server.say(r#"40/chat,{"sid":"s"}"#).await;
        server.say("2").await;
        assert_eq!(server.hear().await, "3");
        server.say(r#"42/chat,["news",{"n":1},"x"]"#).await;
        server
            .say(r#"451-/chat,["file",{"_placeholder":true,"num":0}]"#)
            .await;
        server
            .socket
            .send(Message::Binary(vec![1, 2].into()))
            .await
            .unwrap();
        assert_eq!(server.hear().await, r#"42/chat,7["say","hi"]"#);
        server.say(r#"43/chat,7["ok"]"#).await;
        assert_eq!(server.hear().await, "41/chat,");
    });

    let auth = json!({"token": "t"});
    let (handle, mut events) = connect(&address, "chat", Some(&auth)).await.unwrap();
    assert_eq!(
        next(&mut events).await,
        SocketIoEvent::Event {
            name: "news".into(),
            args: vec![json!({"n": 1}), json!("x")],
        }
    );
    assert_eq!(next(&mut events).await, SocketIoEvent::BinarySkipped);
    let emit = Emit {
        name: "say".into(),
        args: vec![json!("hi")],
        ack: Some(7),
    };
    assert!(handle.emit(emit).await);
    assert_eq!(
        next(&mut events).await,
        SocketIoEvent::Ack {
            id: 7,
            args: vec![json!("ok")],
        }
    );
    drop(handle);
    assert_eq!(next(&mut events).await, SocketIoEvent::Closed(None));
    server.await.unwrap();
}

#[tokio::test]
async fn a_refused_connection_says_why() {
    let (address, listener) = listen().await;
    tokio::spawn(async move {
        let mut server = Server::accept(listener, OPEN).await;
        assert_eq!(server.hear().await, "40");
        server.say(r#"44{"message":"bad token"}"#).await;
        server.hear().await;
    });
    let error = connect(&address, "", None).await.unwrap_err();
    assert!(error.ends_with("bad token"), "{error}");
}

#[tokio::test]
async fn a_server_that_goes_silent_ends_the_session() {
    let (address, listener) = listen().await;
    let server = tokio::spawn(async move {
        let open = r#"{"sid":"e","pingInterval":100,"pingTimeout":100}"#;
        let mut server = Server::accept(listener, open).await;
        server.hear().await;
        server.say(r#"40{"sid":"s"}"#).await;
        server
    });
    let (_handle, mut events) = connect(&address, "/", None).await.unwrap();
    let _silent = server.await.unwrap();
    let closed = next(&mut events).await;
    assert!(
        matches!(&closed, SocketIoEvent::Closed(Some(why)) if why.contains("stopped answering")),
        "{closed:?}"
    );
}
