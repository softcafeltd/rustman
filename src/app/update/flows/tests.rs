use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use iced::{Event, Point, Size, Vector, mouse};
use rustman_core::checks::{Extractor, Subject, VariableScope};
use rustman_core::domain::collection::{Collection, SavedRequest};
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::flow::{FlowEnd, NodeKind, Port};
use rustman_core::store::{Change, WorkspaceStore};

use super::*;
use crate::domain::request::KeyValue;
use crate::message::{AppMsg, AssignmentEdit, FlowEdit, FlowRunMsg, NodeEdit, SidebarMsg};
use crate::state::flows::{NODE_SIZE, NodeChoice};
use crate::state::sidebar::{RenameTarget, TreeDrag};
use crate::test_support::{TempDir, complete};
use crate::test_window::TestWindow;

const COLLECTION: &str = "shop";

fn send(state: &mut AppState, msg: Message) {
    let _ = crate::app::update::update(state, msg);
}

fn flow_msg(state: &mut AppState, msg: FlowMsg) {
    send(state, Message::Flows(msg));
}

fn edited(state: &mut AppState, edit: FlowEdit) {
    flow_msg(state, FlowMsg::Edited(edit));
}

fn node_edited(state: &mut AppState, edit: NodeEdit) {
    edited(state, FlowEdit::Node(edit));
}

fn sidebar(state: &mut AppState, msg: SidebarMsg) {
    send(state, Message::Sidebar(msg));
}

fn click(state: &mut AppState, id: &str) {
    sidebar(state, SidebarMsg::ItemPressed(id.to_owned()));
    sidebar(state, SidebarMsg::ItemDragEnd);
}

fn request(id: &str, order: i64, url: &str) -> SavedRequest {
    let mut request = SavedRequest::new_in_group(COLLECTION.to_owned(), None, id.to_owned(), order);
    request.id = id.to_owned();
    request.url = url.to_owned();
    request
}

/// "Shop" with requests that log in, list ids and get one, and an
/// environment in use.
fn shop(dir: &TempDir, host: &str) -> AppState {
    let mut state = crate::app::scratch_state(dir.path().to_path_buf());
    let collection = Collection {
        baseline_rules: Default::default(),
        id: COLLECTION.to_owned(),
        name: "Shop".to_owned(),
        created_at: 0,
        variables: Vec::new(),
        auth: Default::default(),
        passthrough: Default::default(),
    };
    let mut login = request("login", 0, &format!("{host}/login"));
    let extract = |path: &str, name: &str| {
        Extractor::new(
            Subject::Json(path.to_owned()),
            VariableScope::Environment,
            name,
        )
    };
    login.checks.extractors = vec![extract("$.token", "token")];
    let mut list = request("list", 1, &format!("{host}/items"));
    list.headers = vec![KeyValue {
        key: "Authorization".to_owned(),
        value: "Bearer {{token}}".to_owned(),
        ..KeyValue::new_empty()
    }];
    list.checks.extractors = vec![extract("$.ids", "ids")];
    let detail = request("detail", 2, &format!("{host}/items/{{{{id}}}}"));
    let requests = vec![login, list, detail];
    let env = AppEnvironment {
        id: "local".to_owned(),
        name: "Local".to_owned(),
        ..AppEnvironment::default()
    };
    let mut writes = vec![
        Change::PutCollection(collection.clone()),
        Change::PutEnvironment(env.clone()),
    ];
    writes.extend(
        requests
            .iter()
            .map(|request| Change::PutRequest(Box::new(request.clone()))),
    );
    state.write(writes);
    state.collections.push(collection);
    state.requests.insert(COLLECTION.to_owned(), requests);
    state.environments.push(env);
    state
}

fn with_new_flow(state: &mut AppState) {
    sidebar(state, SidebarMsg::NewFlowIn(COLLECTION.to_owned()));
}

fn flow(state: &AppState) -> &Flow {
    shown_flow(state).expect("a flow is shown")
}

fn editor(state: &AppState) -> &FlowEditor {
    state.flow_editor.as_ref().expect("the editor is there")
}

fn id_of(state: &AppState, name: &str) -> NodeId {
    let node = flow(state).nodes.iter().find(|node| node.name == name);
    node.expect("a node with this name").id.clone()
}

fn stored_flows(state: &AppState) -> Vec<Flow> {
    let store = rustman_store::SqliteStore::from_connection(state.db());
    store.load_workspace().expect("the workspace reads").flows
}

fn add(state: &mut AppState, choice: NodeChoice) -> NodeId {
    edited(state, FlowEdit::NodeAdded(choice));
    editor(state).selected.clone().expect("the new node")
}

fn server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut head = [0; 4_096];
            let read = stream.read(&mut head).unwrap_or(0);
            let head = String::from_utf8_lossy(&head[..read]).into_owned();
            let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
            let is_known = head.to_lowercase().contains("bearer t0k");
            let (status, body) = match path.as_str() {
                "/login" => ("200 OK", r#"{"token":"t0k"}"#.to_owned()),
                "/items" if is_known => ("200 OK", r#"{"ids":[7,8,9]}"#.to_owned()),
                "/items" => ("401 Unauthorized", "{}".to_owned()),
                _ => ("200 OK", format!(r#"{{"path":"{path}"}}"#)),
            };
            log.lock().unwrap().push(path);
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (host, seen)
}

/// The window with a pointer, whose messages reach the app.
struct Hand {
    window: TestWindow,
}

impl Hand {
    fn new(state: &mut AppState) -> Self {
        let mut hand = Self {
            window: TestWindow::new(),
        };
        hand.at(state, Point::ORIGIN, &[]);
        hand
    }

    fn at(&mut self, state: &mut AppState, at: Point, events: &[Event]) {
        for message in self.window.input(state, at, events) {
            send(state, message);
        }
        for message in self.window.input(state, at, &[]) {
            send(state, message);
        }
    }

    fn on_canvas(&mut self, state: &AppState, place: Point) -> Point {
        let canvas = self.window.bounds_of(state, CANVAS_ID).expect("the canvas");
        let at = editor(state).viewport.to_screen(place, canvas.size());
        canvas.position() + Vector::new(at.x, at.y)
    }

    fn drag(&mut self, state: &mut AppState, from: Point, to: Point) {
        let (from, to) = (self.on_canvas(state, from), self.on_canvas(state, to));
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        self.at(state, from, &[press]);
        let moved = Event::Mouse(mouse::Event::CursorMoved { position: to });
        self.at(state, to, &[moved]);
        self.at(state, to, &[release]);
    }

    /// Lets go of a request of the tree over the canvas.
    fn drop_request(&mut self, state: &mut AppState, id: &str, place: Point) {
        state.sidebar.drag = Some(TreeDrag {
            active: true,
            ..TreeDrag::pressed(id.to_owned())
        });
        let at = self.on_canvas(state, place);
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        for message in self.window.input(state, at, &[release]) {
            send(state, message);
        }
        state.sidebar.drag = None;
    }

    fn connect(&mut self, state: &mut AppState, from: &str, port: Port, to: &str) {
        let flow = flow(state);
        let source = flow.node(&id_of(state, from)).unwrap();
        let ports = source.kind.ports();
        let place = ports.iter().position(|own| *own == port).unwrap() + 1;
        let share = place as f32 / (ports.len() + 1) as f32;
        let start = corner(source) + Vector::new(NODE_SIZE.width, NODE_SIZE.height * share);
        let target = flow.node(&id_of(state, to)).unwrap();
        let end = corner(target) + Vector::new(NODE_SIZE.width / 2.0, NODE_SIZE.height / 2.0);
        self.drag(state, start, end);
    }
}

fn corner(node: &rustman_core::flow::Node) -> Point {
    Point::new(node.x as f32, node.y as f32)
}

#[test]
fn a_login_list_and_detail_flow_is_built_with_the_pointer_run_and_kept() {
    let dir = TempDir::new("flow-built");
    let (host, seen) = server();
    let mut state = shop(&dir, &host);
    with_new_flow(&mut state);
    let mut hand = Hand::new(&mut state);
    hand.window.save(&state, "fl2-empty");
    hand.drop_request(&mut state, "login", Point::new(-180.0, -100.0));
    hand.drop_request(&mut state, "list", Point::new(120.0, -100.0));
    hand.connect(&mut state, "login", Port::Ok, "list");
    let list = id_of(&state, "list");
    flow_msg(&mut state, FlowMsg::NodeSelected(Some(list)));
    let each = add(&mut state, NodeChoice::ForEach);
    for edit in [
        NodeEdit::VariableNamed("ids".to_owned()),
        NodeEdit::ItemNamed("id".to_owned()),
    ] {
        node_edited(&mut state, edit);
    }
    assert_eq!(
        flow(&state).target(&id_of(&state, "list"), Port::Ok),
        Some(&each),
        "an added node follows the selected one"
    );
    let from = corner(flow(&state).node(&each).unwrap()) + Vector::new(20.0, 20.0);
    hand.drag(&mut state, from, Point::new(-160.0, 60.0));
    hand.drop_request(&mut state, "detail", Point::new(180.0, 120.0));
    hand.connect(&mut state, "For each", Port::Each, "detail");
    hand.connect(&mut state, "detail", Port::Ok, "For each");
    let built = flow(&state).clone();
    assert_eq!(
        built.target(&id_of(&state, "detail"), Port::Ok),
        Some(&each)
    );
    assert!(
        built
            .nodes
            .iter()
            .all(|node| node.x % 20.0 == 0.0 && node.y % 20.0 == 0.0),
        "nodes sit on the grid"
    );

    let run = FlowMsg::Run(FlowRunMsg::EnvironmentChosen("local".to_owned()));
    flow_msg(&mut state, run);
    let started = Message::Flows(FlowMsg::Run(FlowRunMsg::Started));
    let task = crate::app::update::update(&mut state, started);
    assert!(editor(&state).run.is_running());
    complete(&mut state, task);
    assert_eq!(
        *seen.lock().unwrap(),
        ["/login", "/items", "/items/7", "/items/8", "/items/9"]
    );
    let run = &editor(&state).run;
    assert!(!run.is_running());
    assert_eq!(run.summary.as_ref().unwrap().end, FlowEnd::Finished);
    assert_eq!(
        run.steps.len(),
        9,
        "two requests, four turns, three details"
    );
    let local = &state.environments[0];
    assert_eq!(local.value_of("token").map(String::as_str), Some("t0k"));

    let window = |editor: &FlowEditor| {
        let shown = editor.run.variables();
        shown
            .iter()
            .map(|shown| shown.change.name.clone())
            .collect::<Vec<_>>()
    };
    flow_msg(&mut state, FlowMsg::StepShown(0));
    assert_eq!(window(editor(&state)), ["token"]);
    assert_eq!(editor(&state).selected, Some(id_of(&state, "login")));
    let canvas = hand.window.bounds_of(&state, CANVAS_ID).unwrap();
    assert!(canvas.height > 300.0, "{canvas:?}");
    flow_msg(&mut state, FlowMsg::View(ViewChange::Fitted));
    hand.window.save(&state, "fl2-ran");

    drop(hand);
    let kept = stored_flows(&state);
    assert_eq!(kept, [built], "a restart keeps the layout");
}

#[test]
fn typing_is_one_undo_step_and_every_undo_is_saved() {
    let dir = TempDir::new("flow-undo");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    let delay = add(&mut state, NodeChoice::Delay);
    for typed in ["P", "Pa", "Pause"] {
        node_edited(&mut state, NodeEdit::Named(typed.to_owned()));
    }
    node_edited(&mut state, NodeEdit::Delayed("250".to_owned()));
    node_edited(&mut state, NodeEdit::Delayed("250x".to_owned()));
    let node = flow(&state).node(&delay).unwrap();
    assert_eq!(node.kind, NodeKind::Delay { ms: 250 }, "x isn't a number");
    flow_msg(&mut state, FlowMsg::Undone);
    flow_msg(&mut state, FlowMsg::Undone);
    assert_eq!(flow(&state).nodes[0].name, "Delay");
    flow_msg(&mut state, FlowMsg::Redone);
    assert_eq!(flow(&state).nodes[0].name, "Pause");
    assert_eq!(stored_flows(&state)[0].nodes[0].name, "Pause");
    flow_msg(&mut state, FlowMsg::Undone);
    flow_msg(&mut state, FlowMsg::Undone);
    assert!(flow(&state).nodes.is_empty());
    assert_eq!(editor(&state).selected, None, "its node is gone");
}

#[test]
fn keys_go_through_the_nodes_move_delete_and_open_them() {
    let dir = TempDir::new("flow-keys");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    let first = add(&mut state, NodeChoice::Delay);
    let second = add(&mut state, NodeChoice::Stop);
    let selected = |state: &AppState| editor(state).selected.clone();
    send(&mut state, Message::App(AppMsg::FocusNextField));
    assert_eq!(selected(&state), Some(first.clone()), "goes around");
    send(&mut state, Message::App(AppMsg::FocusPreviousField));
    assert_eq!(selected(&state), Some(second.clone()));
    let before = flow(&state).node(&second).unwrap().clone();
    let nudged = |right, down, far| FlowEdit::Nudged { right, down, far };
    edited(&mut state, nudged(1, 0, false));
    edited(&mut state, nudged(0, -1, true));
    let after = flow(&state).node(&second).unwrap();
    assert_eq!((after.x, after.y), (before.x + 20.0, before.y - 100.0));

    flow_msg(&mut state, FlowMsg::InspectorOpened);
    assert!(!state.flow_canvas_has_keys(), "the name field has them");
    flow_msg(&mut state, FlowMsg::Escaped);
    assert!(state.flow_canvas_has_keys());
    edited(&mut state, FlowEdit::NodeDeleted);
    assert!(flow(&state).node(&second).is_none());
    assert!(flow(&state).edges.is_empty());
    flow_msg(&mut state, FlowMsg::NodeSelected(Some(first)));
    flow_msg(&mut state, FlowMsg::Escaped);
    assert!(editor(&state).is_open && selected(&state).is_none());
    flow_msg(&mut state, FlowMsg::Escaped);
    assert!(!editor(&state).is_open);
}

#[test]
fn problems_follow_the_flow_and_errors_keep_it_from_running() {
    let dir = TempDir::new("flow-problems");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    let node = add(&mut state, NodeChoice::SetVariables);
    node_edited(
        &mut state,
        NodeEdit::Assignment(0, AssignmentEdit::Value("1".to_owned())),
    );
    assert!(editor(&state).has_errors(), "the variable has no name");
    flow_msg(&mut state, FlowMsg::Run(FlowRunMsg::Started));
    assert!(!editor(&state).run.is_running());
    TestWindow::new().save(&state, "fl2-problem");
    node_edited(
        &mut state,
        NodeEdit::Assignment(0, AssignmentEdit::Name("a".to_owned())),
    );
    assert!(!editor(&state).has_errors());

    let sending = add(&mut state, NodeChoice::Request);
    assert!(!editor(&state).has_errors());
    let kind = &flow(&state).node(&sending).unwrap().kind;
    let NodeKind::Request { request_id } = kind.clone() else {
        panic!("a request node");
    };
    sidebar(
        &mut state,
        SidebarMsg::DeleteRequest {
            id: request_id,
            collection_id: COLLECTION.to_owned(),
        },
    );
    assert!(editor(&state).has_errors(), "its request is gone");
    assert_ne!(node, sending);
}

#[test]
fn a_protected_environment_needs_the_tick_and_a_stop_ends_the_run() {
    let dir = TempDir::new("flow-protected");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    state.environments[0].protected = true;
    with_new_flow(&mut state);
    add(&mut state, NodeChoice::Delay);
    node_edited(&mut state, NodeEdit::Delayed("600000".to_owned()));
    let run = |state: &mut AppState, msg| {
        crate::app::update::update(state, Message::Flows(FlowMsg::Run(msg)))
    };
    let chosen = FlowRunMsg::EnvironmentChosen("local".to_owned());
    let _ = run(&mut state, chosen.clone());
    let _ = run(&mut state, FlowRunMsg::Started);
    assert!(!editor(&state).run.is_running(), "not confirmed yet");
    let _ = run(&mut state, FlowRunMsg::ProtectionAcknowledged);
    let _ = run(&mut state, chosen);
    let _ = run(&mut state, FlowRunMsg::Started);
    assert!(
        !editor(&state).run.is_running(),
        "choosing an environment asks again"
    );
    let _ = run(&mut state, FlowRunMsg::ProtectionAcknowledged);
    let task = run(&mut state, FlowRunMsg::Started);
    assert!(editor(&state).run.is_running());
    let _ = run(&mut state, FlowRunMsg::Stopped);
    complete(&mut state, task);
    let shown = &editor(&state).run;
    assert!(shown.stopped && shown.summary.is_none() && !shown.is_running());
}

#[test]
fn a_run_leaves_variables_alone_when_told_to() {
    let dir = TempDir::new("flow-keep");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    add(&mut state, NodeChoice::SetVariables);
    for edit in [
        AssignmentEdit::Name("who".to_owned()),
        AssignmentEdit::Value("me".to_owned()),
    ] {
        node_edited(&mut state, NodeEdit::Assignment(0, edit));
    }
    let run = |state: &mut AppState, msg| {
        let task = crate::app::update::update(state, Message::Flows(FlowMsg::Run(msg)));
        complete(state, task);
    };
    run(
        &mut state,
        FlowRunMsg::EnvironmentChosen("local".to_owned()),
    );
    run(&mut state, FlowRunMsg::KeepChangesToggled);
    run(&mut state, FlowRunMsg::Started);
    assert_eq!(editor(&state).run.variables().len(), 1);
    assert_eq!(state.environments[0].value_of("who"), None);
    run(&mut state, FlowRunMsg::KeepChangesToggled);
    run(&mut state, FlowRunMsg::Started);
    let kept = state.environments[0].value_of("who");
    assert_eq!(kept.map(String::as_str), Some("me"));
}

#[test]
fn the_sidebar_makes_renames_copies_and_deletes_flows() {
    let dir = TempDir::new("flow-sidebar");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    let id = flow(&state).id.clone();
    add(&mut state, NodeChoice::Request);
    sidebar(
        &mut state,
        SidebarMsg::RenameStarted(RenameTarget::Flow { id: id.clone() }),
    );
    sidebar(&mut state, SidebarMsg::RenameEdited("Checkout".to_owned()));
    sidebar(&mut state, SidebarMsg::RenameFinished);
    assert_eq!(flow(&state).name, "Checkout");

    sidebar(&mut state, SidebarMsg::DuplicateFlow(id.clone()));
    sidebar(&mut state, SidebarMsg::RenameFinished);
    assert_eq!(state.flows.len(), 2);
    let copy = flow(&state).clone();
    assert_ne!(copy.id, id, "the copy is shown");
    assert_eq!(copy.nodes[0].kind, state.flows[0].nodes[0].kind);
    assert_ne!(copy.name, "Checkout");

    sidebar(&mut state, SidebarMsg::DeleteFlow(copy.id.clone()));
    assert!(state.flow_editor.is_none());
    assert_eq!(stored_flows(&state).len(), 1);
    sidebar(&mut state, SidebarMsg::UndoDelete);
    assert_eq!(state.flows[1], copy);
    assert_eq!(stored_flows(&state).len(), 2);
}

#[test]
fn the_editor_gives_way_to_a_request_and_keeps_what_it_showed() {
    let dir = TempDir::new("flow-hides");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    let id = flow(&state).id.clone();
    let node = add(&mut state, NodeChoice::Delay);
    click(&mut state, "login");
    assert!(!editor(&state).is_open);
    click(&mut state, &id);
    assert!(editor(&state).is_open);
    assert_eq!(editor(&state).selected, Some(node));
}

#[test]
fn a_request_of_another_collection_is_not_taken() {
    let dir = TempDir::new("flow-foreign");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    let dropped = FlowEdit::RequestDropped {
        request_id: "elsewhere".to_owned(),
        at: Point::ORIGIN,
    };
    edited(&mut state, dropped);
    assert!(flow(&state).nodes.is_empty());
    assert!(state.status_message.is_some());
}

#[test]
fn an_exported_collection_brings_its_flows_along_under_new_ids() {
    use crate::app::tree;
    let dir = TempDir::new("flow-export");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    add(&mut state, NodeChoice::Request);
    let original = flow(&state).clone();
    let exported = tree::collection_from_state(&state, &state.collections[0]);
    assert_eq!(exported.flows, std::slice::from_ref(&original));

    let fresh = tree::with_fresh_ids(exported);
    let copied = fresh.collection.id.clone();
    tree::insert_collection(&mut state, fresh);
    let copy = state
        .flows
        .iter()
        .find(|flow| flow.collection_id == copied)
        .unwrap();
    assert_ne!(copy.id, original.id);
    let NodeKind::Request { request_id } = &copy.nodes[0].kind else {
        panic!("a request node");
    };
    assert!(
        state.requests[&copied]
            .iter()
            .any(|request| &request.id == request_id)
    );
    assert_eq!(stored_flows(&state).len(), 2);
}

#[test]
fn the_view_zooms_and_fits_once_the_canvas_is_known() {
    let dir = TempDir::new("flow-view");
    let mut state = shop(&dir, "http://127.0.0.1:1");
    with_new_flow(&mut state);
    for _ in 0..6 {
        add(&mut state, NodeChoice::Delay);
    }
    flow_msg(&mut state, FlowMsg::CanvasResized(Size::new(600.0, 400.0)));
    let fitted = editor(&state).viewport;
    assert!(fitted.zoom < 1.0, "six nodes are wider than that");
    flow_msg(&mut state, FlowMsg::View(ViewChange::ZoomedIn));
    assert!(editor(&state).viewport.zoom > fitted.zoom);
    flow_msg(&mut state, FlowMsg::CanvasResized(Size::new(500.0, 400.0)));
    assert!(editor(&state).viewport.zoom > fitted.zoom, "stays zoomed");
    flow_msg(&mut state, FlowMsg::View(ViewChange::Fitted));
    assert!(editor(&state).viewport.zoom < fitted.zoom);
}
