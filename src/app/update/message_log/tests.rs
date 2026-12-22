use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

use rustman_core::sse::SseEvent;

use super::*;
use crate::message::{AppMsg, RequestMsg};
use crate::test_support::{TempDir, complete};
use crate::test_window::TestWindow;

const STREAM: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
    Connection: close\r\n\r\nid: 1\nevent: order\ndata: {\"n\":1}\n\ndata: done\n\n";

fn scratch(name: &str) -> (AppState, TempDir) {
    let dir = TempDir::new(name);
    (crate::app::scratch_state(dir.path().to_path_buf()), dir)
}

fn send(state: &mut AppState, msg: Message) -> Task<Message> {
    crate::app::update::update(state, msg)
}

fn update(state: &mut AppState, generation: u64, update: StreamUpdate) -> CancellationToken {
    let stop = CancellationToken::new();
    let tab_id = state.tabs.active_tab().id.clone();
    let _ = send(
        state,
        Message::App(AppMsg::StreamUpdate {
            generation,
            tab_id,
            stop: stop.clone(),
            update,
        }),
    );
    stop
}

fn opened() -> StreamUpdate {
    StreamUpdate::Opened {
        status: 200,
        reason: "OK".into(),
    }
}

fn events(texts: &[&str]) -> StreamUpdate {
    StreamUpdate::Events(
        texts
            .iter()
            .map(|text| ReceivedEvent {
                at_ms: 0,
                event: SseEvent {
                    data: (*text).to_owned(),
                    ..SseEvent::default()
                },
            })
            .collect(),
    )
}

#[test]
fn a_stream_fills_the_log_and_its_tests_read_the_events() {
    let (mut state, _dir) = scratch("sse-send");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/events", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
        stream.write_all(STREAM.as_bytes()).unwrap();
    });
    let tab = state.tabs.active_tab_mut();
    tab.set_url(url);
    tab.test_editor = crate::state::tabs::make_code_editor(
        "pm.test('two', () => pm.expect(pm.response.events.length).to.equal(2));\n\
         pm.test('first', () => pm.expect(pm.response.events[0].event).to.equal('order'));",
        "js",
    );
    let task = send(&mut state, Message::Request(RequestMsg::Send));
    complete(&mut state, task);
    server.join().unwrap();

    let tab = state.tabs.active_tab();
    assert!(!tab.is_loading);
    assert_eq!(tab.active_response_tab, ResponseTab::Events);
    let log = &tab.stream.as_ref().unwrap().log;
    assert_eq!(log.phase, LogPhase::Ended);
    let rows: Vec<_> = log
        .listed(0..log.listed_len())
        .map(|r| {
            (
                r.entry.label.as_str(),
                r.entry.text.as_str(),
                r.entry.note.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [("order", "{\"n\":1}", "id 1"), ("message", "done", "id 1")]
    );
    let response = tab.response.as_ref().unwrap();
    assert!(response.error.is_none() && response.body.ends_with("data: done\n\n"));
    if cfg!(feature = "js-scripts") {
        let passed: Vec<bool> = tab.test_results.iter().map(|test| test.passed).collect();
        assert_eq!(passed, [true, true]);
    }

    let _ = send(&mut state, Message::Request(RequestMsg::Send));
    let tab = state.tabs.active_tab();
    assert!(tab.stream.is_none(), "a new send starts over");
    assert_eq!(tab.active_response_tab, ResponseTab::Body);
}

#[test]
fn cancel_ends_a_live_stream_instead_of_dropping_what_it_brought() {
    let (mut state, _dir) = scratch("sse-stop");
    let tab = state.tabs.active_tab_mut();
    let (generation, cancel) = tab.jobs.start(JobKind::Request);
    tab.is_loading = true;
    let stop = update(&mut state, generation, opened());
    update(&mut state, generation, events(&["a"]));
    let _ = send(&mut state, Message::Request(RequestMsg::Abort));
    assert!(stop.is_cancelled() && !cancel.is_cancelled());
    let tab = state.tabs.active_tab();
    assert!(tab.is_loading, "until its response is in");
    assert_eq!(tab.stream.as_ref().unwrap().log.phase, LogPhase::Stopped);

    update(&mut state, generation + 1, events(&["other"]));
    update(&mut state, generation + 1, opened());
    let log = &state.tabs.active_tab().stream.as_ref().unwrap().log;
    assert_eq!(log.received(), 1, "updates of another send change nothing");
}

#[test]
fn the_live_list_draws_filters_and_opens_a_message() {
    let (mut state, _dir) = scratch("sse-view");
    let tab = state.tabs.active_tab_mut();
    tab.set_url("http://localhost/events".to_owned());
    let (generation, _) = tab.jobs.start(JobKind::Request);
    tab.is_loading = true;
    update(&mut state, generation, opened());
    let orders: Vec<String> = (0..300)
        .map(|n| format!("{{\"order\":{n},\"total\":{}}}", n * 7))
        .collect();
    let orders: Vec<&str> = orders.iter().map(String::as_str).collect();
    update(&mut state, generation, events(&orders));
    let mut window = TestWindow::new();
    let run = |window: &mut TestWindow, state: &mut AppState, msg: Message| {
        let task = send(state, msg);
        for message in window.run(state, task) {
            let _ = send(state, message);
        }
        window.scroll_offset(state, LIST_ID)
    };
    let last = run(
        &mut window,
        &mut state,
        Message::Log(LogMsg::RowPressed(299)),
    )
    .unwrap();
    assert!(last > 1_000.0, "follows the newest: {last}");
    window.save(&state, "event_stream");

    let top = AbsoluteOffset { x: 0.0, y: 280.0 };
    for message in window.run(&state, scroll_to(LIST_ID, top)) {
        let _ = send(&mut state, message);
    }
    assert!(
        state
            .tabs
            .active_tab()
            .stream
            .as_ref()
            .unwrap()
            .log
            .is_scrolled_back
    );
    let away = run(
        &mut window,
        &mut state,
        Message::Request(RequestMsg::NewTab),
    );
    assert_eq!(away, None);
    let back = run(
        &mut window,
        &mut state,
        Message::Request(RequestMsg::SwitchTab(0)),
    );
    assert_eq!(back, Some(280.0), "where it was left");

    let _ = send(
        &mut state,
        Message::Log(LogMsg::FilterEdited("order\":29".into())),
    );
    let _ = send(&mut state, Message::Log(LogMsg::Paused(true)));
    let tab = state.tabs.active_tab();
    let log = &tab.stream.as_ref().unwrap().log;
    assert_eq!(log.listed_len(), 11);
    assert!(log.open.as_ref().unwrap().copied.contains("\"order\": 299"));
}
