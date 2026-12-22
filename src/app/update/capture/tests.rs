mod rules;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use rustman_core::capture::{CaptureKind, MAX_CAPTURES};
use rustman_core::domain::collection::{Collection, SavedRequest};
use rustman_serve::ProxyEvent;

use super::*;
use crate::message::{ImportMsg, SidebarMsg};
use crate::state::capture::{CaptureUse, Shell};
use crate::test_support::{TempDir, complete, outputs};
use crate::test_window::TestWindow;

fn app() -> (AppState, TempDir) {
    let dir = TempDir::new("capture");
    (crate::app::scratch_state(dir.path().to_path_buf()), dir)
}

fn send(state: &mut AppState, msg: CaptureMsg) {
    let _ = crate::app::update::update(state, Message::Capture(msg));
}

fn send_and_complete(state: &mut AppState, msg: CaptureMsg) {
    let task = crate::app::update::update(state, Message::Capture(msg));
    complete(state, task);
}

fn answered(id: u64, url: &str) -> Capture {
    let mut capture = Capture {
        id,
        method: "GET".into(),
        url: url.into(),
        status: Some(200),
        request_headers: vec![("Authorization".into(), "Bearer live-token".into())],
        response_headers: vec![("Content-Type".into(), "application/json".into())],
        finished: true,
        ..Capture::default()
    };
    capture.response_body.add(b"{\"a\":1}", 100);
    capture
}

fn with_captures(state: &mut AppState, captures: impl IntoIterator<Item = Capture>) {
    state.capture.is_open = true;
    for capture in captures {
        state.capture.put(capture);
    }
    state.capture.refresh();
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn server_answering_once() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = [0; 2_048];
        let _ = stream.read(&mut head);
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
        );
    });
    port
}

fn get_through(proxy: u16, url: &str) -> String {
    let mut stream = (0..200)
        .find_map(|_| {
            TcpStream::connect(("127.0.0.1", proxy))
                .inspect_err(|_| thread::sleep(Duration::from_millis(20)))
                .ok()
        })
        .expect("the proxy listens");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let head = format!("GET {url} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn a_call_through_the_started_proxy_is_listed_and_opens_in_a_tab() {
    let (mut state, _dir) = app();
    send(&mut state, CaptureMsg::Toggled);
    std::hint::black_box(crate::ui::layout::view(&state));
    let port = free_port();
    send(
        &mut state,
        CaptureMsg::FieldEdited(CaptureField::Port, port.to_string()),
    );
    let task = crate::app::update::update(&mut state, Message::Capture(CaptureMsg::Started));
    let cancel = state.capture.running.as_ref().unwrap().cancel.clone();
    let url = format!("http://127.0.0.1:{}/hi?x=1", server_answering_once());
    let called = url.clone();
    let caller = thread::spawn(move || {
        let answer = get_through(port, &called);
        cancel.cancel();
        answer
    });
    complete(&mut state, task);
    assert!(caller.join().unwrap().ends_with("hello"));
    assert!(state.capture.running.is_none(), "it reported its end");
    assert_eq!(state.capture.listed, [1]);

    send_and_complete(&mut state, CaptureMsg::RowPressed(1));
    let detail = state.capture.detail.as_ref().unwrap();
    assert_eq!(detail.response.body, "hello");
    std::hint::black_box(crate::ui::layout::view(&state));

    let tabs = state.tabs.tabs.len();
    send_and_complete(&mut state, CaptureMsg::Used(1, CaptureUse::Tab));
    assert!(!state.capture.is_open, "the tab is shown");
    assert_eq!(state.tabs.tabs.len(), tabs + 1);
    let tab = state.tabs.active_tab();
    assert_eq!((tab.url.as_str(), &tab.saved_as), (url.as_str(), &None));
    assert_eq!(tab.response.as_ref().unwrap().body, "hello");
}

#[test]
fn a_port_in_use_and_a_wrong_one_are_named() {
    let (mut state, _dir) = app();
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    for (typed, problem) in [
        (port.to_string(), "already in use"),
        ("99999".to_owned(), "not a port"),
    ] {
        send(
            &mut state,
            CaptureMsg::FieldEdited(CaptureField::Port, typed),
        );
        send_and_complete(&mut state, CaptureMsg::Started);
        assert!(state.capture.running.is_none());
        let shown = state.capture.problem.as_deref().unwrap();
        assert!(shown.contains(problem), "{shown}");
    }
    send(
        &mut state,
        CaptureMsg::FieldEdited(CaptureField::Port, "8x".into()),
    );
    assert_eq!(state.capture.settings.port, "99999", "letters aren't taken");
}

#[test]
fn without_a_certificate_the_proxy_starts_and_says_nothing_is_decrypted() {
    let (mut state, _dir) = app();
    send(
        &mut state,
        CaptureMsg::FieldEdited(CaptureField::Port, String::new()),
    );
    send(&mut state, CaptureMsg::HostDecrypted("api.test:443".into()));
    assert_eq!(state.capture.settings.decrypt, "api.test");
    send(&mut state, CaptureMsg::HostDecrypted("b.test".into()));
    assert_eq!(state.capture.settings.decrypt, "api.test, b.test");
    send(
        &mut state,
        CaptureMsg::AuthorityLoaded {
            result: Ok(None),
            then_start: true,
        },
    );
    assert!(state.capture.running.is_some());
    let problem = state.capture.problem.as_deref().unwrap();
    assert!(problem.contains("isn't decrypted"), "{problem}");
    state.capture.is_open = true;
    std::hint::black_box(crate::ui::layout::view(&state));

    crate::app::session::persist_session(&mut state);
    let dir = state.data_dir.clone();
    drop(state);
    let state = crate::app::boot::load(dir);
    assert_eq!(state.capture.settings.decrypt, "api.test, b.test");
}

#[test]
fn rows_are_selected_one_by_one_by_range_and_none() {
    use iced::keyboard::Modifiers;
    let (mut state, _dir) = app();
    with_captures(&mut state, (1..=5).map(|id| answered(id, "http://a.test/")));
    let mut press = |modifiers, id| {
        state.keyboard_modifiers = modifiers;
        send(&mut state, CaptureMsg::RowPressed(id));
        state.capture.selected.iter().copied().collect::<Vec<_>>()
    };
    assert_eq!(press(Modifiers::empty(), 2), [2]);
    assert_eq!(press(Modifiers::SHIFT, 4), [2, 3, 4]);
    assert_eq!(press(Modifiers::COMMAND, 3), [2, 4]);
    assert_eq!(press(Modifiers::empty(), 5), [5]);
    assert!(press(Modifiers::empty(), 5).is_empty());
    assert_eq!(state.capture.focused, None);
}

#[test]
fn a_search_lists_what_matches_and_late_events_of_an_old_run_are_dropped() {
    let (mut state, _dir) = app();
    with_captures(
        &mut state,
        [
            answered(1, "http://a.test/users"),
            answered(2, "http://a.test/orders"),
        ],
    );
    send(&mut state, CaptureMsg::SearchEdited("users".into()));
    assert_eq!(state.capture.listed, [1]);
    send(&mut state, CaptureMsg::KindSelected(CaptureKind::Errors));
    assert!(state.capture.listed.is_empty());
    std::hint::black_box(crate::ui::layout::view(&state));
    send(
        &mut state,
        CaptureMsg::Events {
            generation: 7,
            events: vec![ProxyEvent::Captured(Box::new(answered(3, "http://b.test")))],
        },
    );
    assert_eq!(state.capture.buffer.len(), 2);
}

#[test]
fn an_answer_becomes_an_example_of_the_request_behind_a_base_url() {
    let (mut state, _dir) = app();
    let collection = Collection::new("Shop".into());
    let mut request = SavedRequest::new_in(collection.id.clone(), "User".into());
    request.url = "{{base}}/users/{{id}}".into();
    let (collection_id, request_id) = (collection.id.clone(), request.id.clone());
    state.collections.push(collection);
    state
        .requests
        .insert(collection_id.clone(), vec![request.clone()]);
    let _ = crate::app::update::update(
        &mut state,
        Message::Sidebar(SidebarMsg::RequestOpened(request_id)),
    );
    with_captures(
        &mut state,
        [
            answered(1, "https://shop.test/api/v1/users/7?full=1"),
            answered(2, "https://shop.test/other"),
        ],
    );
    send(&mut state, CaptureMsg::ExamplesListed(2));
    assert!(state.capture.menu.is_none());
    assert!(
        state
            .status_message
            .as_deref()
            .unwrap()
            .contains("No saved")
    );

    send_and_complete(&mut state, CaptureMsg::RowPressed(1));
    send(&mut state, CaptureMsg::ExamplesListed(1));
    let Some(CaptureMenu::Examples(targets)) = state.capture.menu.clone() else {
        panic!("the request is offered")
    };
    assert_eq!(targets[0].label, "User in Shop");
    std::hint::black_box(crate::ui::layout::view(&state));
    let purpose = CaptureUse::Example(targets[0].clone());
    send_and_complete(&mut state, CaptureMsg::Used(1, purpose));
    let saved = &state.requests[&collection_id][0].examples;
    assert_eq!((saved.len(), saved[0].status), (1, 200));
    assert_eq!(saved[0].body, "{\"a\":1}");
    assert_eq!(state.tabs.active_tab().examples.len(), 1);
    assert!(state.capture.is_open, "the view stays");
}

#[test]
fn saving_asks_where_and_a_cut_request_is_not_replayed() {
    let (mut state, _dir) = app();
    let mut cut = answered(2, "http://a.test/upload");
    cut.method = "POST".into();
    cut.request_body.add(b"0123456789", 4);
    with_captures(&mut state, [answered(1, "http://a.test/users"), cut]);
    let tabs = state.tabs.tabs.len();
    send_and_complete(&mut state, CaptureMsg::Used(2, CaptureUse::Replay));
    assert_eq!(state.tabs.tabs.len(), tabs);
    assert!(
        state
            .status_message
            .as_deref()
            .unwrap()
            .contains("Not sent")
    );

    send_and_complete(&mut state, CaptureMsg::Used(1, CaptureUse::Collection));
    assert_eq!(state.save_dialog.as_ref().unwrap().name, "GET /users");
}

#[test]
fn an_export_masks_credentials_unless_asked_not_to() {
    let (mut state, _dir) = app();
    let mut tunnel = answered(2, "a.test:443");
    tunnel.tunnel = true;
    with_captures(&mut state, [answered(1, "http://a.test/users"), tunnel]);
    send(&mut state, CaptureMsg::ExportAsked);
    let captures = state.har_export.clone().unwrap().captures.unwrap();
    assert_eq!(captures.len(), 1, "a tunnel has nothing to export");
    std::hint::black_box(crate::ui::layout::view(&state));
    for include_secrets in [false, true] {
        let task = crate::app::update::import::write_captures(captures.clone(), include_secrets);
        let Some(Message::Import(ImportMsg::CapturesExported { text, .. })) =
            outputs(task).into_iter().next()
        else {
            panic!("the file's text is made")
        };
        assert_eq!(text.contains("live-token"), include_secrets);
        assert!(text.contains("http://a.test/users"));
    }
}

#[test]
fn opening_a_request_leaves_the_view_and_copying_needs_a_running_proxy() {
    let (mut state, _dir) = app();
    send(&mut state, CaptureMsg::Toggled);
    assert!(state.capture.is_open);
    let _ = crate::app::update::update(
        &mut state,
        Message::Request(crate::message::RequestMsg::SwitchTab(0)),
    );
    assert!(!state.capture.is_open);
    send(&mut state, CaptureMsg::ProxySettingsCopied(Shell::Posix));
    assert!(state.status_message.is_none());
}

/// The real widgets, scrolled as the running app scrolls them.
#[test]
fn the_list_follows_new_captures_and_keeps_its_place_when_a_detail_opens() {
    let (mut state, _dir) = app();
    let mut window = TestWindow::new();
    let generation = with_running_proxy(&mut state);
    let mut offsets = Vec::new();
    for batch in 0..3_u64 {
        let events = (1..=200)
            .map(|n| ProxyEvent::Captured(Box::new(varied(batch * 200 + n))))
            .collect();
        let msg = CaptureMsg::Events { generation, events };
        let task = crate::app::update::update(&mut state, Message::Capture(msg));
        for message in window.run(&state, task) {
            let _ = crate::app::update::update(&mut state, message);
        }
        offsets.push(window.scroll_offset(&state, LIST_ID).unwrap());
    }
    let rows = |n: f32| n * crate::ui::theme::ROW_HEIGHT;
    assert!(
        (offsets[1] - offsets[0] - rows(200.0)).abs() < 1.0,
        "{offsets:?}"
    );
    assert!(
        (offsets[2] - offsets[1] - rows(200.0)).abs() < 1.0,
        "{offsets:?}"
    );
    assert!(!state.capture.is_scrolled_back);
    window.save(&state, "capture_list");

    let up = iced::widget::operation::scroll_to(
        LIST_ID,
        iced::widget::scrollable::AbsoluteOffset { x: 0.0, y: 2_800.0 },
    );
    for message in window.run(&state, up) {
        let _ = crate::app::update::update(&mut state, message);
    }
    assert!(state.capture.is_scrolled_back);
    send_and_complete(&mut state, CaptureMsg::RowPressed(105));
    send(&mut state, CaptureMsg::HostsToggled);
    assert_eq!(window.scroll_offset(&state, LIST_ID), Some(2_800.0));
    window.save(&state, "capture_detail");
}

/// Marks a proxy as running without serving, and returns its generation.
fn with_running_proxy(state: &mut AppState) -> u64 {
    send(state, CaptureMsg::Toggled);
    send(
        state,
        CaptureMsg::FieldEdited(CaptureField::Port, String::new()),
    );
    send(state, CaptureMsg::Started);
    let running = state.capture.running.as_mut().unwrap();
    running.port = Some(8_899);
    running.generation
}

fn varied(id: u64) -> Capture {
    let host = ["api.shop.test", "cdn.shop.test:8443", "auth.test"][(id % 3) as usize];
    let mut capture = answered(id, &format!("https://{host}/v1/items/{id}?page=2"));
    capture.timings.total_ms = id * 37 % 2_300;
    match id % 11 {
        0 => capture.status = Some(503),
        3 => capture.status = Some(404),
        5 => {
            capture.tunnel = true;
            capture.method = "CONNECT".into();
            capture.url = format!("{host}:443");
            capture.status = None;
        }
        7 => {
            capture.status = None;
            capture.error = Some("connection refused".into());
        }
        9 => capture.method = "POST".into(),
        _ => {}
    }
    capture
}

#[test]
#[ignore = "bench: frames of the capture view with every capture kept"]
fn bench_five_thousand_captures() {
    use crate::app::update::sidebar::open_bench::{Frames, load_fonts};
    load_fonts();
    let (mut state, _dir) = app();
    let mut frames = Frames::new();
    let count = MAX_CAPTURES as u64;
    with_captures(&mut state, (1..=count).map(varied));
    let started = std::time::Instant::now();
    state.capture.search.text = "test 200".into();
    state.capture.refresh();
    eprintln!("BENCH search in {count}: {:?}", started.elapsed());
    state.capture.search.text.clear();
    state.capture.refresh();
    for label in ["first", "again"] {
        frames.frame(&format!("captures {label}"), &state);
    }
    state.capture.is_scrolled_back = true;
    for screen in 1..=5_u8 {
        state.capture.scroll_offset = f32::from(screen) * 20_000.0;
        frames.frame("captures scrolled", &state);
    }
}
