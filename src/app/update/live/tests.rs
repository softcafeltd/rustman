use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use rustman_core::domain::environment::AppEnvironment;
use rustman_http::socketio;
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message as Frame;

use super::*;
use crate::message::{RequestMsg, SocketIoEdit};
use crate::state::live::LiveHandle;
use crate::state::tabs::RequestTabState;
use crate::test_support::{TempDir, complete};
use crate::test_window::TestWindow;

mod mqtt;

const PATIENCE: Duration = Duration::from_secs(10);

fn scratch(name: &str) -> (AppState, TempDir) {
    let dir = TempDir::new(name);
    let mut state = crate::app::scratch_state(dir.path().to_path_buf());
    let tab = state.tabs.active_tab_mut();
    tab.protocol = Protocol::SocketIo;
    tab.revealed = true;
    (state, dir)
}

fn send(state: &mut AppState, msg: Message) -> Task<Message> {
    crate::app::update::update(state, msg)
}

fn edit(state: &mut AppState, edit: SocketIoEdit) -> Task<Message> {
    send(state, Message::Live(LiveMsg::SocketIo(edit)))
}

fn paste(text: &str) -> iced::widget::text_editor::Action {
    use iced::widget::text_editor::{Action, Edit};
    Action::Edit(Edit::Paste(std::sync::Arc::new(text.to_owned())))
}

fn rows(state: &AppState) -> Vec<(bool, String, String)> {
    let log = &state.tabs.active_tab().live.session.as_ref().unwrap().log;
    log.listed(0..log.listed_len())
        .map(|row| {
            (
                row.entry.is_sent,
                row.entry.label.clone(),
                row.entry.text.clone(),
            )
        })
        .collect()
}

async fn hear(socket: &mut WebSocketStream<TcpStream>) -> String {
    let frame = tokio::time::timeout(PATIENCE, socket.next()).await;
    frame
        .unwrap()
        .unwrap()
        .unwrap()
        .into_text()
        .unwrap()
        .as_str()
        .to_owned()
}

/// Accepts one session, says `lines`, then hears `heard` messages before it
/// closes; returns those and the connect packet.
fn serve(
    runtime: &Runtime,
    lines: &'static [&'static str],
    heard: usize,
) -> (String, JoinHandle<Vec<String>>) {
    let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = runtime.spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let open = r#"0{"sid":"e","pingInterval":25000,"pingTimeout":20000}"#;
        socket.send(Frame::Text(open.into())).await.unwrap();
        let mut got = vec![hear(&mut socket).await];
        for line in lines {
            socket.send(Frame::Text((*line).into())).await.unwrap();
        }
        for _ in 0..heard {
            got.push(hear(&mut socket).await);
        }
        socket.close(None).await.unwrap();
        got
    });
    (address, server)
}

#[test]
fn a_session_lists_the_events_it_listens_to_and_ends_with_the_server() {
    let runtime = Runtime::new().unwrap();
    let (address, server) = serve(
        &runtime,
        &[
            r#"40/chat,{"sid":"s"}"#,
            r#"42/chat,["news",{"n":1}]"#,
            r#"42/chat,["noise",1]"#,
            r#"42/chat,["news","a","b"]"#,
        ],
        0,
    );
    let (mut state, _dir) = scratch("sio-receive");
    state.environments = vec![AppEnvironment {
        id: "e".into(),
        name: "e".into(),
        variables: [
            ("address".to_owned(), address),
            ("token".to_owned(), "t".to_owned()),
        ]
        .into(),
        is_active: true,
        ..Default::default()
    }];
    state
        .tabs
        .active_tab_mut()
        .set_url("{{address}}".to_owned());
    let _ = edit(&mut state, SocketIoEdit::Namespace("/chat".into()));
    let _ = edit(&mut state, SocketIoEdit::Listen("news".into()));
    let auth = paste(r#"{"token": "{{token}}"}"#);
    let _ = edit(&mut state, SocketIoEdit::Auth(auth));
    assert!(state.tabs.active_tab().modified);

    let task = send(&mut state, Message::Request(RequestMsg::Send));
    let live = &state.tabs.active_tab().live;
    assert_eq!(
        live.session.as_ref().unwrap().log.phase,
        LogPhase::Connecting
    );
    complete(&mut state, task);

    assert_eq!(
        runtime.block_on(server).unwrap(),
        [r#"40/chat,{"token":"t"}"#]
    );
    let received = |text: &str| (false, "news".to_owned(), text.to_owned());
    assert_eq!(
        rows(&state),
        [received(r#"{"n":1}"#), received(r#"["a","b"]"#)]
    );
    let session = state.tabs.active_tab().live.session.as_ref().unwrap();
    assert!(matches!(session.log.phase, LogPhase::Broken(_)));
    assert!(session.handle.is_none());
}

#[test]
fn emitting_sends_the_arguments_and_logs_them() {
    let runtime = Runtime::new().unwrap();
    let (address, server) = serve(&runtime, &[r#"40{"sid":"s"}"#], 2);
    let (mut state, _dir) = scratch("sio-emit");
    let (handle, _events) = runtime
        .block_on(socketio::connect(&address, "/", None))
        .unwrap();
    let session = LiveSession::connecting();
    let id = session.id;
    let tab = state.tabs.active_tab_mut();
    let tab_id = tab.id.clone();
    tab.live.session = Some(session);

    let _ = edit(&mut state, SocketIoEdit::EventName("say".into()));
    let _ = edit(&mut state, SocketIoEdit::Emitted);
    let live = &state.tabs.active_tab().live;
    assert_eq!(live.problem.as_deref(), Some("Connect first."));

    let opened = LiveMsg::Happened {
        tab_id,
        session: id,
        event: LiveEvent::Opened(LiveHandle::SocketIo(handle)),
    };
    let _ = send(&mut state, Message::Live(opened));
    let _ = edit(&mut state, SocketIoEdit::Args(paste("[1, ")));
    let _ = edit(&mut state, SocketIoEdit::Emitted);
    let problem = state.tabs.active_tab().live.problem.clone().unwrap();
    assert!(problem.starts_with("Arguments must be JSON"), "{problem}");

    let _ = edit(&mut state, SocketIoEdit::Args(paste("\"two\"]")));
    let task = edit(&mut state, SocketIoEdit::Emitted);
    complete(&mut state, task);
    let _ = edit(&mut state, SocketIoEdit::WantsAck(true));
    let task = edit(&mut state, SocketIoEdit::Emitted);
    complete(&mut state, task);

    let heard = runtime.block_on(server).unwrap();
    assert_eq!(
        heard,
        ["40", r#"42["say",1,"two"]"#, r#"421["say",1,"two"]"#]
    );
    let sent = (true, "say".to_owned(), r#"[1,"two"]"#.to_owned());
    assert_eq!(rows(&state), [sent.clone(), sent]);
    assert!(state.tabs.active_tab().live.problem.is_none());
}

#[test]
fn disconnecting_and_closing_the_tab_end_the_session() {
    let (mut state, _dir) = scratch("sio-stop");
    let _ = send(&mut state, Message::Live(LiveMsg::Connected));
    let live = &state.tabs.active_tab().live;
    assert!(
        live.session.is_none() && live.problem.is_some(),
        "no address"
    );

    let tab = state.tabs.active_tab_mut();
    tab.set_url("http://localhost:1".to_owned());
    let tab_id = tab.id.clone();
    let _connecting = send(&mut state, Message::Live(LiveMsg::Connected));
    let session = state.tabs.active_tab().live.session.as_ref().unwrap();
    let (first, stop) = (session.id, session.stop.clone());
    let _again = send(&mut state, Message::Live(LiveMsg::Connected));
    assert_eq!(
        state.tabs.active_tab().live.session.as_ref().unwrap().id,
        first,
        "one session at a time"
    );
    let _ = send(&mut state, Message::Live(LiveMsg::Disconnected));
    assert!(stop.is_cancelled());
    let late = LiveMsg::Happened {
        tab_id,
        session: first,
        event: LiveEvent::Failed("late".into()),
    };
    let _ = send(&mut state, Message::Live(late));
    let phase = |state: &AppState| {
        let session = state.tabs.active_tab().live.session.as_ref();
        session.unwrap().log.phase.clone()
    };
    assert_eq!(phase(&state), LogPhase::Stopped);

    let _connecting = send(&mut state, Message::Live(LiveMsg::Connected));
    let session = state.tabs.active_tab().live.session.as_ref().unwrap();
    let stop = session.stop.clone();
    state.tabs.tabs[0] = RequestTabState::new();
    assert!(stop.is_cancelled());
}

#[test]
fn what_was_typed_is_saved_and_comes_back() {
    let (mut state, _dir) = scratch("sio-saved");
    let _ = edit(&mut state, SocketIoEdit::Namespace("/chat".into()));
    let _ = edit(&mut state, SocketIoEdit::Args(paste("[1]")));
    let tab = state.tabs.active_tab();
    let snapshot = crate::state::tabs::TabSnapshot::from(tab);
    let back = RequestTabState::from_snapshot(snapshot);
    assert_eq!(back.protocol_options, tab.protocol_options);
    assert_eq!(back.live.args.text().trim_end(), "[1]");
}

#[test]
fn the_editor_and_its_messages_draw() {
    let (mut state, _dir) = scratch("sio-view");
    let tab = state.tabs.active_tab_mut();
    tab.set_url("http://localhost:3000".to_owned());
    tab.protocol_options.socket_io.namespace = "/chat".into();
    tab.protocol_options.socket_io.emit_event = "message".into();
    let mut session = LiveSession::connecting();
    session.log.phase = LogPhase::Live;
    for (is_sent, label, text) in [
        (false, "welcome", r#"{"room":"lobby","people":3}"#),
        (true, "message", r#"{"text":"hello"}"#),
        (false, "Acknowledged", r#"{"ok":true}"#),
    ] {
        session.log.push(LogEntry {
            at_ms: 0,
            is_sent,
            label: label.into(),
            text: text.into(),
            note: String::new(),
        });
    }
    tab.live.session = Some(session);
    let mut window = TestWindow::new();
    window.save(&state, "socket_io_wide");
    state.horizontal_layout = !state.horizontal_layout;
    window.save(&state, "socket_io_other_layout");
    assert!(
        window
            .scroll_offset(&state, crate::ui::message_log::LIST_ID)
            .is_some()
    );
}
