use std::net::TcpListener;
use std::thread;

use iced::widget::text_editor::{Action, Edit};
use rustman_core::capture::PausedMessage;
use rustman_core::domain::collection::Collection;

use super::{answered, app, free_port, get_through, send, server_answering_once};
use crate::app::update::capture::*;
use crate::message::{PausedMsg, RulesMsg};
use crate::state::capture::rules::{ActionKind, PausedForm, RuleField};
use crate::test_window::TestWindow;
use rustman_core::capture::{MessageSide, PausedCall, RuleAction};

fn rules(state: &mut AppState, msg: RulesMsg) {
    send(state, CaptureMsg::Rules(msg));
}

fn typed(state: &mut AppState, field: RuleField, text: &str) {
    rules(state, RulesMsg::FieldEdited(field, text.to_owned()));
}

fn paused(state: &mut AppState, msg: PausedMsg) {
    send(state, CaptureMsg::Paused(msg));
}

fn stored(state: &AppState) -> Vec<rustman_core::capture::ProxyRule> {
    use rustman_core::store::WorkspaceStore as _;
    drop(state.db());
    rustman_store::SqliteStore::open(&state.data_dir)
        .unwrap()
        .load_workspace()
        .unwrap()
        .proxy_rules
}

#[test]
fn rules_are_added_changed_moved_and_stored() {
    let (mut state, _dir) = app();
    rules(&mut state, RulesMsg::Toggled);
    rules(&mut state, RulesMsg::Added);
    rules(&mut state, RulesMsg::KindSelected(ActionKind::Delay));
    typed(&mut state, RuleField::DelayMs, "soon");
    rules(&mut state, RulesMsg::Saved);
    let form = state.capture.rule_form.as_ref().unwrap();
    assert!(form.problem.is_some() && state.capture.rules.is_empty());
    typed(&mut state, RuleField::DelayMs, "20");
    rules(&mut state, RulesMsg::Saved);

    state
        .capture
        .put(answered(4, "https://a.test:8443/v1/items?x=1"));
    rules(&mut state, RulesMsg::AddedFor(4));
    let calls = &state.capture.rule_form.as_ref().unwrap().calls;
    assert_eq!(
        (&*calls.method, &*calls.hosts, &*calls.path),
        ("GET", "a.test:8443", "/v1/items")
    );
    rules(&mut state, RulesMsg::Saved);
    let ids: Vec<String> = state.capture.rules.iter().map(|r| r.id.clone()).collect();

    rules(&mut state, RulesMsg::MovedUp(ids[1].clone()));
    rules(&mut state, RulesMsg::MovedUp(ids[1].clone()));
    rules(&mut state, RulesMsg::EnabledToggled(ids[0].clone()));
    rules(&mut state, RulesMsg::Edited(ids[0].clone()));
    typed(&mut state, RuleField::DelayMs, "30");
    rules(&mut state, RulesMsg::Saved);
    let kept = stored(&state);
    assert_eq!(kept, state.capture.rules);
    assert_eq!(
        kept.iter().map(|rule| &rule.id).collect::<Vec<_>>(),
        [&ids[1], &ids[0]]
    );
    assert_eq!(kept[1].action, RuleAction::Delay { ms: 30 });
    assert!(!kept[1].enabled, "editing leaves a rule switched off");

    rules(&mut state, RulesMsg::Deleted(ids[1].clone()));
    assert_eq!(stored(&state).len(), 1);
}

/// Runs the proxy `task` serves, applying each message as it arrives.
fn drive(state: &mut AppState, task: Task<Message>, mut after_each: impl FnMut(&mut AppState)) {
    use futures_util::StreamExt as _;
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(message) = action {
                    let _ = crate::app::update::update(state, message);
                    after_each(state);
                }
            }
        });
}

#[test]
fn an_answer_is_edited_at_a_breakpoint_of_the_running_proxy() {
    let (mut state, _dir) = app();
    rules(&mut state, RulesMsg::Added);
    rules(&mut state, RulesMsg::PauseToggled(MessageSide::Request));
    rules(&mut state, RulesMsg::PauseToggled(MessageSide::Response));
    typed(&mut state, RuleField::Path, "/hi*");
    rules(&mut state, RulesMsg::Saved);
    let port = free_port();
    send(
        &mut state,
        CaptureMsg::FieldEdited(CaptureField::Port, port.to_string()),
    );
    let task = crate::app::update::update(&mut state, Message::Capture(CaptureMsg::Started));
    let cancel = state.capture.running.as_ref().unwrap().cancel.clone();
    let url = format!("http://127.0.0.1:{}/hi", server_answering_once());
    let caller = thread::spawn(move || {
        let answer = get_through(port, &url);
        cancel.cancel();
        answer
    });
    let mut pauses = 0;
    drive(&mut state, task, |state| {
        let Some(form) = state.capture.paused.first() else {
            return;
        };
        pauses += 1;
        assert_eq!(form.status, "200");
        assert!(
            state
                .status_message
                .as_ref()
                .unwrap()
                .contains("breakpoint")
        );
        paused(state, PausedMsg::StatusEdited("nonsense".into()));
        paused(state, PausedMsg::Continued);
        assert!(state.capture.paused[0].problem.is_some(), "still held");
        paused(state, PausedMsg::StatusEdited("404".into()));
        paused(state, PausedMsg::BodyEdited(Action::SelectAll));
        let new = Edit::Paste(Arc::new("edited".into()));
        paused(state, PausedMsg::BodyEdited(Action::Edit(new)));
        paused(state, PausedMsg::Continued);
        assert!(state.capture.paused.is_empty());
    });
    let answer = caller.join().unwrap();
    assert_eq!(pauses, 1);
    assert!(answer.starts_with("HTTP/1.1 404 "), "{answer}");
    assert!(answer.ends_with("edited"), "{answer}");
    let capture = state.capture.buffer.get(1).unwrap();
    assert_eq!(capture.status, Some(404));
}

#[test]
fn a_rule_answers_from_a_collection_as_it_is_now() {
    let (mut state, _dir) = app();
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let mut collection = Collection::new("Shop".into());
    collection.id = "c".into();
    state.collections.push(collection);
    let mut request =
        rustman_core::domain::collection::SavedRequest::new_in("c".into(), "hi".into());
    request.url = "{{base_url}}/hi".into();
    request.examples = rustman_core::example::SavedExample::from_parts(
        "ok",
        200,
        "OK",
        &[],
        "from the collection",
        0,
    )
    .into_iter()
    .collect();
    rules(&mut state, RulesMsg::Added);
    rules(&mut state, RulesMsg::KindSelected(ActionKind::MapMock));
    rules(&mut state, RulesMsg::MockSelected("c".into()));
    rules(&mut state, RulesMsg::Saved);
    let port = free_port();
    send(
        &mut state,
        CaptureMsg::FieldEdited(CaptureField::Port, port.to_string()),
    );
    let task = crate::app::update::update(&mut state, Message::Capture(CaptureMsg::Started));
    let cancel = state.capture.running.as_ref().unwrap().cancel.clone();
    crate::app::update::sidebar::add_request(&mut state, request);
    let _ = crate::app::update::update(&mut state, Message::App(crate::message::AppMsg::Noop));
    let caller = thread::spawn(move || {
        let answer = get_through(port, &format!("http://127.0.0.1:{closed}/hi"));
        cancel.cancel();
        answer
    });
    drive(&mut state, task, |_| {});
    let answer = caller.join().unwrap();
    assert!(answer.ends_with("from the collection"), "{answer}");
}

#[test]
fn the_rules_and_the_breakpoint_editor_are_drawn() {
    let (mut state, _dir) = app();
    let mut window = TestWindow::new();
    send(&mut state, CaptureMsg::Toggled);
    for id in 1..=3 {
        state
            .capture
            .put(answered(id, &format!("https://a.test/v1/items/{id}")));
    }
    state.capture.refresh();
    rules(&mut state, RulesMsg::Toggled);
    window.save(&state, "rules_empty");
    for (kind, field, text) in [
        (
            ActionKind::MapRemote,
            RuleField::Address,
            "http://localhost:3000",
        ),
        (ActionKind::RemoveHeader, RuleField::HeaderName, "Cookie"),
        (ActionKind::Delay, RuleField::DelayMs, "800"),
    ] {
        rules(&mut state, RulesMsg::AddedFor(1));
        rules(&mut state, RulesMsg::KindSelected(kind));
        typed(&mut state, field, text);
        rules(&mut state, RulesMsg::Saved);
    }
    window.save(&state, "rules_list");
    for kind in ActionKind::ALL {
        rules(&mut state, RulesMsg::Added);
        rules(&mut state, RulesMsg::KindSelected(kind));
        if kind == ActionKind::SetHeader {
            rules(&mut state, RulesMsg::Saved);
            window.save(&state, "rules_form");
        }
        let _ = window.scroll_offset(&state, LIST_ID);
    }
    rules(&mut state, RulesMsg::FormClosed);
    rules(&mut state, RulesMsg::Toggled);
    for status in [None, Some(200)] {
        state.capture.paused = vec![PausedForm::new(PausedCall {
            id: 1,
            message: PausedMessage {
                method: "POST".into(),
                url: "https://a.test/v1/items".into(),
                status,
                headers: vec![
                    ("content-type".into(), "application/json".into()),
                    ("x-request-id".into(), "7f3a".into()),
                ],
                body: b"{\n  \"name\": \"Tea\"\n}".to_vec(),
            },
            until: 1_766_400_000_000,
        })];
        window.save(
            &state,
            if status.is_some() {
                "paused_response"
            } else {
                "paused_request"
            },
        );
    }
}
