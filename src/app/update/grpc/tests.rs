use rustman_core::domain::protocol::Protocol;
#[cfg(feature = "grpc")]
use rustman_core::run::HttpTransport as _;
use rustman_testkit::grpc::shop_proto;
#[cfg(feature = "grpc")]
use rustman_testkit::grpc::{V1, shop};
#[cfg(feature = "grpc")]
use tokio::runtime::Runtime;

use super::*;
use crate::services::codegen::Lang;
#[cfg(feature = "grpc")]
use crate::state::message_log::LogPhase;
#[cfg(feature = "grpc")]
use crate::state::tabs::make_code_editor;
use crate::test_support::{TempDir, complete};
use crate::test_window::TestWindow;

fn scratch(name: &str) -> (AppState, TempDir) {
    let dir = TempDir::new(name);
    let mut state = crate::app::scratch_state(dir.path().to_path_buf());
    state.tabs.new_tab_for(Protocol::Grpc);
    (state, dir)
}

fn send(state: &mut AppState, msg: Message) {
    let task = crate::app::update::update(state, msg);
    complete(state, task);
}

fn grpc(state: &mut AppState, msg: GrpcMsg) {
    send(state, Message::Grpc(msg));
}

#[cfg(feature = "grpc")]
fn body(state: &AppState) -> String {
    state.tabs.active_tab().body_editor.content()
}

#[cfg(feature = "grpc")]
#[test]
fn a_call_is_picked_filled_in_sent_and_tested() {
    let runtime = Runtime::new().unwrap();
    let _entered = runtime.enter();
    let (address, _) = runtime.block_on(shop(V1));
    let (mut state, _dir) = scratch("grpc-call");
    grpc(&mut state, GrpcMsg::Load);
    assert!(state.tabs.active_tab().grpc.problem.is_some(), "no address");
    state.tabs.active_tab_mut().set_url(address);
    grpc(&mut state, GrpcMsg::Load);
    let panel = &state.tabs.active_tab().grpc;
    assert_eq!((panel.methods.len(), &panel.problem), (4, &None));
    grpc(
        &mut state,
        GrpcMsg::MethodPicked("shop.v1.Shop/GetItem".into()),
    );
    assert!(body(&state).contains("\"asOf\""), "{}", body(&state));

    let tab = state.tabs.active_tab_mut();
    tab.body_editor = make_code_editor(r#"{"id": "a1"}"#, "json");
    grpc(
        &mut state,
        GrpcMsg::MethodPicked("shop.v1.Shop/GetItem".into()),
    );
    assert_eq!(body(&state), r#"{"id": "a1"}"#, "an edited message stays");
    let script = r#"
        pm.test("reply", () => {
            pm.expect(pm.response.code).to.equal(0);
            pm.expect(pm.response.status).to.equal("OK");
            pm.expect(pm.response.json().price.units).to.equal("5");
        });
    "#;
    state.tabs.active_tab_mut().test_editor = make_code_editor(script, "js");
    send(&mut state, Message::Request(RequestMsg::Send));
    let tab = state.tabs.active_tab();
    let response = tab.response.as_ref().unwrap();
    assert_eq!(response.error, None);
    assert_eq!((response.status, response.code()), (200, 0));
    assert_eq!(tab.response_view.as_ref().unwrap().status, "0 OK");
    if cfg!(feature = "js-scripts") {
        assert_eq!(tab.test_results.len(), 1, "{:?}", tab.script_error);
        assert!(tab.test_results.iter().all(|test| test.passed));
    }
    let mut window = TestWindow::new();
    window.save(&state, "grpc_method");
    let tab = state.tabs.active_tab_mut();
    tab.active_request_tab = crate::message::RequestTab::Body;
    tab.active_response_tab = crate::message::ResponseTab::Headers;
    window.save(&state, "grpc_message");
}

#[cfg(not(feature = "grpc"))]
#[test]
fn a_build_without_grpc_says_so() {
    let (mut state, _dir) = scratch("grpc-missing");
    let tab = state.tabs.active_tab_mut();
    tab.set_url("localhost:1".to_owned());
    grpc(&mut state, GrpcMsg::Load);
    let missing = Some("This build has no gRPC support.".to_owned());
    assert_eq!(state.tabs.active_tab().grpc.problem, missing);
    send(&mut state, Message::Request(RequestMsg::Send));
    let response = state.tabs.active_tab().response.as_ref().unwrap();
    assert_eq!(response.error, missing);
}

#[test]
fn files_are_listed_once_and_drawn() {
    let (mut state, _dir) = scratch("grpc-files");
    grpc(&mut state, GrpcMsg::SourceSelected(GrpcSource::Files));
    let file = shop_proto().display().to_string();
    let folder = shop_proto().parent().unwrap().display().to_string();
    grpc(
        &mut state,
        GrpcMsg::FilesPicked(vec![file.clone(), file.clone()]),
    );
    grpc(&mut state, GrpcMsg::ImportPathPicked(folder.clone()));
    let options = &state.tabs.active_tab().protocol_options.grpc;
    assert_eq!(
        (&options.files, &options.import_paths),
        (&vec![file], &vec![folder])
    );
    grpc(&mut state, GrpcMsg::MethodTyped("watch".into()));
    let panel = &state.tabs.active_tab().grpc;
    if cfg!(feature = "grpc") {
        let listed: Vec<_> = panel.listed("watch").map(|m| m.path.as_str()).collect();
        assert_eq!(listed, ["shop.v1.Shop/Watch"]);
        assert_eq!(panel.listed("SHOP.v1.shop/watch").count(), 4);
    }
    let mut window = TestWindow::new();
    window.save(&state, "grpc_files");

    grpc(&mut state, GrpcMsg::ImportPathRemoved(0));
    grpc(&mut state, GrpcMsg::FileRemoved(0));
    grpc(&mut state, GrpcMsg::FileRemoved(7));
    let tab = state.tabs.active_tab();
    assert!(tab.protocol_options.grpc.files.is_empty() && tab.grpc.methods.is_empty());
}

#[test]
fn an_answer_that_was_replaced_is_dropped() {
    let (mut state, _dir) = scratch("grpc-stale");
    let tab = state.tabs.active_tab_mut();
    let tab_id = tab.id.clone();
    let (generation, _cancel) = tab.jobs.start(JobKind::Describe);
    let _ = tab.jobs.start(JobKind::Describe);
    grpc(
        &mut state,
        GrpcMsg::Loaded {
            tab_id,
            generation,
            methods: Err("old".into()),
        },
    );
    assert_eq!(state.tabs.active_tab().grpc.problem, None);
}

#[test]
fn a_call_is_written_as_grpcurl_whatever_language_was_chosen() {
    let (mut state, _dir) = scratch("grpc-code");
    state.chrome.code_lang = Lang::PhpCurl;
    let tab = state.tabs.active_tab_mut();
    tab.set_url("localhost:50051".to_owned());
    tab.protocol_options.grpc.method = "a.B/C".into();
    send(&mut state, Message::Request(RequestMsg::OpenCodeDialog));
    assert!(state.curl_modal_open);
    assert!(state.curl_modal_command.starts_with("grpcurl"));
    TestWindow::new().save(&state, "grpc_code");
}

#[cfg(feature = "grpc")]
#[test]
fn a_secret_is_not_sent_to_another_host_to_ask_for_methods() {
    let runtime = Runtime::new().unwrap();
    let _entered = runtime.enter();
    let (address, _) = runtime.block_on(shop(V1));
    let (mut state, _dir) = scratch("grpc-leak");
    state.environments = vec![crate::domain::environment::AppEnvironment {
        id: "prod".into(),
        name: "production".into(),
        variables: [("token".to_owned(), "s3cret-value".to_owned())].into(),
        secret: ["token".to_owned()].into(),
        is_active: true,
        allowed_hosts: "api.test".into(),
        ..Default::default()
    }];
    let tab = state.tabs.active_tab_mut();
    tab.set_url(address);
    tab.auth_type = crate::domain::request::AuthType::Bearer;
    tab.bearer_token = "{{token}}".into();
    grpc(&mut state, GrpcMsg::Load);
    let panel = &state.tabs.active_tab().grpc;
    assert!(panel.methods.is_empty() && !panel.is_loading);
    let problem = panel.problem.clone().unwrap();
    assert!(
        problem.contains("token") && !problem.contains("s3cret"),
        "{problem}"
    );

    state.environments[0].allowed_hosts = "localhost, 127.0.0.1".into();
    grpc(&mut state, GrpcMsg::Load);
    let panel = &state.tabs.active_tab().grpc;
    assert_eq!((panel.methods.len(), &panel.problem), (4, &None));
}

#[cfg(feature = "grpc")]
#[test]
fn a_stream_of_replies_is_shown_and_tested_when_it_ends() {
    let runtime = Runtime::new().unwrap();
    let _entered = runtime.enter();
    let (address, _) = runtime.block_on(shop(V1));
    let (mut state, _dir) = scratch("grpc-watch");
    let tab = state.tabs.active_tab_mut();
    tab.set_url(address);
    tab.protocol_options.grpc.method = "shop.v1.Shop/Watch".into();
    tab.body_editor = make_code_editor(r#"{"id": "a1"}"#, "json");
    let script = r#"
        pm.test("all", () => {
            const names = pm.response.messages.all().map((m) => m.data.name);
            pm.expect(names.join()).to.equal("one,two,three");
            pm.expect(pm.response.messages.count()).to.equal(3);
            pm.expect(pm.response.messages.idx(1).data.id).to.equal("a1");
            pm.expect(pm.response.json().length).to.equal(3);
        });
    "#;
    tab.test_editor = make_code_editor(script, "js");
    send(&mut state, Message::Request(RequestMsg::Send));
    let tab = state.tabs.active_tab();
    let stream = tab.stream.as_ref().unwrap();
    assert!(stream.is_call && stream.outbox.is_none());
    assert_eq!(
        (stream.log.received(), &stream.log.phase),
        (3, &LogPhase::Ended)
    );
    assert_eq!(tab.response.as_ref().unwrap().code(), 0);
    if cfg!(feature = "js-scripts") {
        assert_eq!(tab.test_results.len(), 1, "{:?}", tab.script_error);
        assert!(tab.test_results[0].passed, "{:?}", tab.script_logs);
    }
    TestWindow::new().save(&state, "grpc_watched");
}

#[cfg(feature = "grpc")]
#[test]
fn messages_are_typed_and_sent_while_a_call_is_open() {
    let runtime = Runtime::new().unwrap();
    let _entered = runtime.enter();
    let (address, _) = runtime.block_on(shop(V1));
    let (mut state, _dir) = scratch("grpc-chat");
    let tab = state.tabs.active_tab_mut();
    tab.set_url(address);
    tab.protocol_options.grpc.method = "shop.v1.Shop/Chat".into();
    tab.is_loading = true;
    let (generation, _cancel) = tab.jobs.start(JobKind::Request);
    let (tab_id, request) = (tab.id.clone(), tab.to_request());

    let (updates, mut received) = tokio::sync::mpsc::channel(8);
    let stop = tokio_util::sync::CancellationToken::new();
    let sink = rustman_http::EventSink {
        updates,
        stop: stop.clone(),
    };
    let transport = state.transport().unwrap().with_events(sink);
    let call = runtime.spawn(async move {
        let options = request_ops::send_options(std::time::Duration::from_secs(10), None);
        transport.send(request.resolve(None), &options).await
    });
    let mut arrive = |state: &mut AppState| {
        let update = runtime.block_on(received.recv()).unwrap();
        send(
            state,
            Message::App(AppMsg::StreamUpdate {
                generation,
                tab_id: tab_id.clone(),
                stop: stop.clone(),
                update,
            }),
        );
    };
    arrive(&mut state);
    let tab = state.tabs.active_tab_mut();
    assert_eq!(tab.active_request_tab, crate::message::RequestTab::Body);
    tab.modified = false;
    for id in ["a", "b"] {
        let typed = format!("{{\n  \"id\": \"{id}\"\n}}");
        state.tabs.active_tab_mut().body_editor = make_code_editor(&typed, "json");
        grpc(&mut state, GrpcMsg::SendMessage);
        assert_eq!(state.status_message, None);
        arrive(&mut state);
    }
    state.tabs.active_tab_mut().body_editor = make_code_editor("{\"nope\": 1}", "json");
    grpc(&mut state, GrpcMsg::SendMessage);
    assert!(state.status_message.as_ref().unwrap().contains("nope"));
    let log = &state.tabs.active_tab().stream.as_ref().unwrap().log;
    assert_eq!((log.received(), log.phase.clone()), (4, LogPhase::Live));
    TestWindow::new().save(&state, "grpc_chat");

    grpc(&mut state, GrpcMsg::EndStream);
    assert!(
        state
            .tabs
            .active_tab()
            .stream
            .as_ref()
            .unwrap()
            .outbox
            .is_none()
    );
    let response = runtime.block_on(call).unwrap().unwrap();
    assert_eq!(response.reason, "OK");
    assert!(!state.tabs.active_tab().modified);
}
