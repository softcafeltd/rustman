use rustman_core::domain::mqtt::MqttVersion;

use super::*;
use crate::message::MqttEdit;

fn mqtt(state: &mut AppState, edit: MqttEdit) -> Task<Message> {
    send(state, Message::Live(LiveMsg::Mqtt(edit)))
}

fn mqtt_scratch(name: &str) -> (AppState, TempDir) {
    let (mut state, dir) = scratch(name);
    state.tabs.active_tab_mut().protocol = Protocol::Mqtt;
    (state, dir)
}

#[cfg(feature = "mqtt")]
mod sessions {
    use rustman_core::domain::mqtt::{PayloadFormat, Qos};
    use rustman_http::ClientOptions;
    use rustman_http::mqtt::connect as mqtt_connect;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;
    use crate::message::MessageEdit;

    async fn hear_packet(socket: &mut TcpStream) -> Vec<u8> {
        let mut head = [0; 2];
        let read = socket.read_exact(&mut head);
        tokio::time::timeout(PATIENCE, read).await.unwrap().unwrap();
        assert!(head[1] < 128);
        let mut body = vec![0; head[1].into()];
        socket.read_exact(&mut body).await.unwrap();
        [&head[..], &body].concat()
    }

    /// Accepts one 3.1.1 session, hears `before` packets, sends `said`, hears
    /// `after` more and closes. Returns the packets after the first.
    fn broker(
        runtime: &Runtime,
        before: usize,
        said: &'static [u8],
        after: usize,
    ) -> (String, JoinHandle<Vec<Vec<u8>>>) {
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let address = format!("mqtt://{}", listener.local_addr().unwrap());
        let server = runtime.spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            hear_packet(&mut socket).await;
            socket.write_all(&[0x20, 2, 0, 0]).await.unwrap();
            let mut heard = Vec::new();
            for _ in 0..before {
                heard.push(hear_packet(&mut socket).await);
            }
            socket.write_all(said).await.unwrap();
            for _ in 0..after {
                heard.push(hear_packet(&mut socket).await);
            }
            socket.shutdown().await.unwrap();
            heard
        });
        (address, server)
    }

    #[test]
    fn an_mqtt_session_subscribes_and_lists_what_it_gets() {
        let runtime = Runtime::new().unwrap();
        let (address, server) = broker(
            &runtime,
            1,
            b"\x90\x03\x00\x01\x00\x31\x05\x00\x01thi\x30\x05\x00\x01t\xff\x00",
            0,
        );
        let (mut state, _dir) = mqtt_scratch("mqtt-receive");
        let tab = state.tabs.active_tab_mut();
        tab.set_url(address);
        for (index, filter) in ["t", ""].into_iter().enumerate() {
            let _ = mqtt(&mut state, MqttEdit::SubscriptionAdded);
            let typed = MqttEdit::SubscriptionFilter(index, filter.into());
            let _ = mqtt(&mut state, typed);
        }
        let task = send(&mut state, Message::Request(RequestMsg::Send));
        complete(&mut state, task);
        assert_eq!(
            runtime.block_on(server).unwrap(),
            [b"\x82\x06\x00\x01\x00\x01t\x00"]
        );
        let got = |label: &str, text: &str| (false, label.to_owned(), text.to_owned());
        assert_eq!(
            rows(&state),
            [
                got("t", "Subscribed"),
                got("t", "hi"),
                got("t", &crate::state::tabs::WsMessage::binary(&[0xff, 0]).text),
            ]
        );
        let session = state.tabs.active_tab().live.session.as_ref().unwrap();
        assert!(matches!(session.log.phase, LogPhase::Broken(_)));
    }

    #[test]
    fn mqtt_publishes_and_changes_subscriptions_while_connected() {
        let runtime = Runtime::new().unwrap();
        let (address, server) = broker(&runtime, 0, b"", 3);
        let (mut state, _dir) = mqtt_scratch("mqtt-send");
        let (handle, _events) = runtime
            .block_on(mqtt_connect(
                &address,
                rustman_core::domain::mqtt::MqttOptions::default(),
                &ClientOptions::default(),
            ))
            .unwrap();
        let mut session = LiveSession::connecting();
        session.handle = Some(LiveHandle::Mqtt(handle));
        session.log.phase = LogPhase::Live;
        state.tabs.active_tab_mut().live.session = Some(session);

        let publish = |edit| MqttEdit::Publish(edit);
        let _ = mqtt(&mut state, publish(MessageEdit::Topic("a/#".into())));
        let _ = mqtt(&mut state, MqttEdit::Published);
        assert!(state.tabs.active_tab().live.problem.is_some(), "a wildcard");
        let _ = mqtt(&mut state, publish(MessageEdit::Topic("a".into())));
        let hex = MessageEdit::FormatSelected(PayloadFormat::Hex);
        let _ = mqtt(&mut state, publish(hex));
        let _ = mqtt(&mut state, publish(MessageEdit::Payload(paste("68 69"))));
        let _ = mqtt(&mut state, publish(MessageEdit::Retain(true)));
        let task = mqtt(&mut state, MqttEdit::Published);
        complete(&mut state, task);

        let _ = mqtt(&mut state, MqttEdit::SubscriptionAdded);
        let _ = mqtt(&mut state, MqttEdit::SubscriptionFilter(0, "b".into()));
        let _ = mqtt(&mut state, MqttEdit::SubscriptionQos(0, Qos::AtLeastOnce));
        let task = mqtt(&mut state, MqttEdit::SubscriptionSubmitted(0));
        complete(&mut state, task);
        let task = mqtt(&mut state, MqttEdit::SubscriptionRemoved(0));
        complete(&mut state, task);

        assert_eq!(
            runtime.block_on(server).unwrap(),
            [
                &b"\x31\x05\x00\x01ahi"[..],
                b"\x82\x06\x00\x01\x00\x01b\x01",
                b"\xa2\x05\x00\x02\x00\x01b",
            ]
        );
        assert_eq!(rows(&state), [(true, "a".to_owned(), "hi".to_owned())]);
        let options = &state.tabs.active_tab().protocol_options.mqtt;
        assert!(options.subscriptions.is_empty());
    }
}

#[cfg(not(feature = "mqtt"))]
#[test]
fn a_build_without_mqtt_says_so() {
    let (mut state, _dir) = mqtt_scratch("mqtt-missing");
    let tab = state.tabs.active_tab_mut();
    tab.set_url("mqtt://localhost".to_owned());
    let task = send(&mut state, Message::Request(RequestMsg::Send));
    complete(&mut state, task);
    let session = state.tabs.active_tab().live.session.as_ref().unwrap();
    assert_eq!(
        session.log.phase,
        LogPhase::Failed("This build has no MQTT support.".to_owned())
    );
}

#[test]
fn the_mqtt_editor_draws() {
    let (mut state, _dir) = mqtt_scratch("mqtt-view");
    let _ = mqtt(&mut state, MqttEdit::VersionSelected(MqttVersion::V5));
    let _ = mqtt(&mut state, MqttEdit::KeepAlive("x".into()));
    let _ = mqtt(&mut state, MqttEdit::KeepAlive("30".into()));
    for (index, filter) in ["sensors/+/temperature", "alerts/#"]
        .into_iter()
        .enumerate()
    {
        let _ = mqtt(&mut state, MqttEdit::SubscriptionAdded);
        let typed = MqttEdit::SubscriptionFilter(index, filter.into());
        let _ = mqtt(&mut state, typed);
    }
    let tab = state.tabs.active_tab_mut();
    assert_eq!(tab.protocol_options.mqtt.keep_alive, 30);
    tab.set_url("mqtt://localhost:1883".to_owned());
    let mut session = LiveSession::connecting();
    session.log.phase = LogPhase::Live;
    for (is_sent, label, text, note) in [
        (false, "sensors/+/temperature", "Subscribed", "QoS 0"),
        (
            false,
            "sensors/kitchen/temperature",
            "{\"c\":21.5}",
            "QoS 1, retained",
        ),
        (true, "alerts/test", "hello", "QoS 0"),
    ] {
        session.log.push(LogEntry {
            at_ms: 0,
            is_sent,
            label: label.into(),
            text: text.into(),
            note: note.into(),
        });
    }
    tab.live.session = Some(session);
    let mut window = TestWindow::new();
    window.save(&state, "mqtt_wide");
    let _ = mqtt(&mut state, MqttEdit::WillToggled(true));
    state.horizontal_layout = !state.horizontal_layout;
    window.save(&state, "mqtt_other_layout");
    assert!(
        window
            .scroll_offset(&state, crate::ui::message_log::LIST_ID)
            .is_some()
    );
}
