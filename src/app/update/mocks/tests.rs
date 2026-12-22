use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use rustman_core::domain::collection::Collection;
use rustman_core::domain::environment::AppEnvironment;

use super::*;
use crate::message::SidebarPanel;
use crate::test_support::{TempDir, complete};

fn send(state: &mut AppState, msg: MocksMsg) {
    let _ = crate::app::update::update(state, Message::Mocks(msg));
}

fn state_with_a_collection() -> (AppState, TempDir, String) {
    let dir = TempDir::new("mocks");
    let mut state = crate::app::scratch_state(dir.path().to_path_buf());
    let collection = Collection::new("Shop".into());
    let id = collection.id.clone();
    let mut request = SavedRequest::new_in(id.clone(), "Items".into());
    request.url = "{{base}}/items".into();
    request.examples = SavedExample::from_parts("ok", 200, "OK", &[], "[1]", 0)
        .into_iter()
        .collect();
    state.write(vec![
        Change::PutCollection(collection.clone()),
        Change::PutRequest(Box::new(request.clone())),
    ]);
    state.collections.push(collection);
    state.requests.insert(id.clone(), vec![request]);
    state.sidebar.panel = SidebarPanel::Mocks;
    (state, dir, id)
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn get(port: u16, path: &str) -> String {
    let mut stream = (0..200)
        .find_map(|_| {
            TcpStream::connect(("127.0.0.1", port))
                .inspect_err(|_| thread::sleep(Duration::from_millis(20)))
                .ok()
        })
        .expect("the mock listens");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let head = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

fn hit(state: &mut AppState, id: &str, path: &str, status: u16) {
    let generation = state.mock_panel.running[id].generation;
    send(
        state,
        MocksMsg::Event {
            collection_id: id.to_owned(),
            generation,
            event: ServeEvent::Hit {
                method: "GET".into(),
                path: path.into(),
                matched: None,
                status,
                ms: 1,
            },
        },
    );
}

#[test]
fn a_mock_starts_answers_and_stops_from_the_app() {
    let (mut state, _dir, id) = state_with_a_collection();
    let port = free_port();
    send(&mut state, MocksMsg::SettingsToggled(id.clone()));
    send(
        &mut state,
        MocksMsg::FieldEdited(MockField::Port, port.to_string()),
    );
    let task =
        crate::app::update::update(&mut state, Message::Mocks(MocksMsg::Started(id.clone())));
    assert!(state.mock_panel.is_running(&id));
    let cancel = state.mock_panel.running[&id].cancel.clone();
    let caller = thread::spawn(move || {
        let answers = (get(port, "/items"), get(port, "/nothing"));
        cancel.cancel();
        answers
    });
    complete(&mut state, task);
    let (found, missing) = caller.join().unwrap();
    assert!(found.starts_with("HTTP/1.1 200 ") && found.ends_with("[1]"));
    assert!(missing.starts_with("HTTP/1.1 404 "));

    assert!(!state.mock_panel.is_running(&id), "it reported its end");
    let hits: Vec<_> = state
        .mock_panel
        .hits
        .iter()
        .map(|hit| (hit.path.as_str(), hit.is_unknown()))
        .collect();
    assert_eq!(hits, [("/nothing", true), ("/items", false)]);
    std::hint::black_box(crate::ui::layout::view(&state));
    let opened = state.mock_panel.hits[1].request_id.clone().unwrap();
    send(&mut state, MocksMsg::HitOpened(opened));
    assert_eq!(state.tabs.active_tab().url, "{{base}}/items");
}

#[test]
fn a_port_in_use_is_named_and_the_mock_can_start_again() {
    let (mut state, _dir, id) = state_with_a_collection();
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    send(&mut state, MocksMsg::SettingsToggled(id.clone()));
    send(
        &mut state,
        MocksMsg::FieldEdited(MockField::Port, port.to_string()),
    );
    let task =
        crate::app::update::update(&mut state, Message::Mocks(MocksMsg::Started(id.clone())));
    complete(&mut state, task);
    assert_eq!(
        state.mock_panel.errors[&id],
        format!("Port {port} is already in use by another program")
    );
    assert!(!state.mock_panel.is_running(&id));
    std::hint::black_box(crate::ui::layout::view(&state));
}

#[test]
fn settings_are_stored_as_they_become_valid() {
    let (mut state, _dir, id) = state_with_a_collection();
    send(&mut state, MocksMsg::SettingsToggled(id.clone()));
    for (field, text) in [
        (MockField::Port, "4010"),
        (MockField::Port, "99999"),
        (MockField::Port, "4x"),
        (MockField::BasePath, "/v1"),
        (MockField::MinMs, "20"),
    ] {
        send(&mut state, MocksMsg::FieldEdited(field, text.into()));
    }
    send(&mut state, MocksMsg::AutoStartToggled(id.clone()));
    send(&mut state, MocksMsg::CorsToggled(id.clone()));
    let form = state.mock_panel.form.clone().unwrap();
    assert_eq!(form.port, "99999", "what was typed stays to be corrected");
    drop(state.db());
    let stored = crate::app::scratch_state(state.data_dir.clone()).mocks;
    let [mock] = stored.as_slice() else {
        panic!("{stored:?}")
    };
    assert_eq!(mock.port, Some(4010));
    assert_eq!(mock.options.base_path, "/v1");
    assert_eq!(
        (mock.options.latency.min_ms, mock.options.latency.max_ms),
        (20, 20)
    );
    assert!(mock.auto_start && !mock.options.cors);
}

#[test]
fn the_base_url_goes_into_the_chosen_environment() {
    let (mut state, _dir, id) = state_with_a_collection();
    state.environments = vec![AppEnvironment {
        id: "env".into(),
        name: "Local".into(),
        ..Default::default()
    }];
    send(&mut state, MocksMsg::SettingsToggled(id.clone()));
    let save = MocksMsg::BaseUrlSaved {
        collection_id: id.clone(),
        env_id: "env".into(),
    };
    send(&mut state, save.clone());
    assert!(
        state.environments[0].variables.is_empty(),
        "no port is known before a start"
    );
    send(
        &mut state,
        MocksMsg::FieldEdited(MockField::Port, "4010".into()),
    );
    send(
        &mut state,
        MocksMsg::FieldEdited(MockField::BasePath, "v1/".into()),
    );
    send(&mut state, save);
    assert_eq!(
        state.environments[0].variables["mockUrl"],
        "http://127.0.0.1:4010/v1"
    );
}

#[test]
fn an_unknown_call_becomes_a_request_that_the_running_mock_answers() {
    let (mut state, _dir, id) = state_with_a_collection();
    send(&mut state, MocksMsg::SettingsToggled(id.clone()));
    send(
        &mut state,
        MocksMsg::FieldEdited(MockField::BasePath, "/v1".into()),
    );
    send(&mut state, MocksMsg::Started(id.clone()));
    hit(&mut state, &id, "/v1/orders?page=2", 404);
    hit(&mut state, &id, "/v1/orders?page=2", 404);
    let hit_id = state.mock_panel.hits[0].id;
    send(&mut state, MocksMsg::RequestFromHit(hit_id));

    let made = state.requests[&id].last().unwrap().clone();
    assert_eq!(made.url, "{{mockUrl}}/orders");
    assert_eq!(
        (made.params[0].key.as_str(), made.params[0].value.as_str()),
        ("page", "2")
    );
    assert_eq!(made.examples.len(), 1);
    assert!(state.mock_panel.hits.iter().all(|hit| !hit.is_unknown()));
    let engine = engine_of(&state, &id).unwrap();
    assert!(
        engine
            .table()
            .routes()
            .iter()
            .any(|route| route.path == "/v1/orders")
    );
    assert_eq!(made.name, "GET /orders");
}

#[test]
fn deleting_the_collection_ends_its_mock() {
    let (mut state, _dir, id) = state_with_a_collection();
    send(&mut state, MocksMsg::Started(id.clone()));
    let cancel = state.mock_panel.running[&id].cancel.clone();
    let _ = crate::app::update::update(
        &mut state,
        Message::Sidebar(SidebarMsg::DeleteAsked(
            crate::state::sidebar::DeleteTarget::Collection(id.clone()),
        )),
    );
    let _ = crate::app::update::update(&mut state, Message::Sidebar(SidebarMsg::DeleteConfirmed));
    assert!(cancel.is_cancelled());
    assert!(state.mocks.is_empty() && state.mock_panel.running.is_empty());
}

#[test]
fn a_marked_param_is_toggled_on_and_off() {
    let mut mock = Mock::new("c".into());
    let toggle = |mock: &mut Mock| {
        toggle_matcher(mock, "r".into(), MatcherKind::Param, "page".into());
    };
    toggle(&mut mock);
    assert_eq!(mock.options.matchers["r"].params, ["page"]);
    toggle(&mut mock);
    assert!(mock.options.matchers.is_empty());
}

#[test]
fn a_linked_spec_answers_and_its_settings_show_only_with_one() {
    let (mut state, _dir, id) = state_with_a_collection();
    let spec = r#"{"openapi":"3.0.0","paths":{"/pets":{"get":{"responses":{"200":{"description":"ok"}}}}}}"#;
    state
        .attach_spec(&id, "Pets".into(), spec.to_owned())
        .unwrap();
    send(&mut state, MocksMsg::SettingsToggled(id.clone()));
    std::hint::black_box(crate::ui::layout::view(&state));
    let pets = rustman_core::mock::Incoming {
        method: "GET".into(),
        path: "/pets".into(),
        ..Default::default()
    };
    let status = |state: &AppState| {
        engine_of(state, &id)
            .unwrap()
            .answer(&pets, 0)
            .response
            .status
    };
    assert_eq!(status(&state), 200);
    send(&mut state, MocksMsg::SpecToggled(id.clone()));
    assert_eq!(status(&state), 404);
    send(&mut state, MocksMsg::ValidationToggled(id.clone()));
    assert!(mock_of(&state, &id).unwrap().options.validate);
}
