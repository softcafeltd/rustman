use std::cell::{Cell, RefCell};
use std::future::{Future, ready};
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use super::*;
use crate::batch::Batch;
use crate::checks::{Check, Op, Subject, VariableScope};
use crate::domain::collection::{Collection, SavedRequest};
use crate::domain::environment::AppEnvironment;
use crate::domain::headers::Headers;
use crate::domain::resolved::ResolvedRequest;
use crate::run::{BodySize, Clock, HttpTransport, Response, Runner, SendOptions, TransportError};
use crate::script::DisabledHost;

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = future.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

#[derive(Clone, Default)]
struct Server {
    urls: Rc<RefCell<Vec<String>>>,
}

impl HttpTransport for Server {
    fn send(
        &self,
        request: ResolvedRequest<'_>,
        _options: &SendOptions,
    ) -> impl Future<Output = Result<Response, TransportError>> + Send {
        let url = request.url.to_string();
        self.urls.borrow_mut().push(url.clone());
        let status = if url.ends_with("/fail") { 500 } else { 200 };
        ready(Ok(Response {
            status,
            reason: String::new(),
            headers: Headers::default(),
            body: b"{}".to_vec(),
            truncated: false,
            size: BodySize::default(),
            redirects: Vec::new(),
            sent: None,
            attempts: 1,
            timings: None,
            grpc: None,
        }))
    }
}

#[derive(Clone, Default)]
struct Still(Cell<u64>);

impl Clock for Still {
    fn now(&self) -> Duration {
        Duration::from_millis(self.0.get())
    }
}

fn collection() -> Collection {
    Collection::new("c".into())
}

fn request(collection: &Collection, id: &str, url: &str) -> SavedRequest {
    let mut request = SavedRequest::new_in(collection.id.clone(), id.into());
    request.id = id.into();
    request.url = url.into();
    request
}

fn node(id: &str, kind: NodeKind) -> Node {
    Node {
        id: id.into(),
        name: id.into(),
        kind,
        x: 0.0,
        y: 0.0,
    }
}

fn request_node(id: &str) -> Node {
    node(
        id,
        NodeKind::Request {
            request_id: id.into(),
        },
    )
}

fn edge(from: &str, port: Port, to: &str) -> Edge {
    Edge {
        from: from.into(),
        port,
        to: to.into(),
    }
}

fn flow(entry: &str, nodes: Vec<Node>, edges: Vec<Edge>) -> Flow {
    Flow {
        id: "f".into(),
        collection_id: "c".into(),
        name: "f".into(),
        nodes,
        edges,
        entry: entry.into(),
    }
}

fn execute(flow: &Flow, requests: &[SavedRequest]) -> (FlowSummary, Vec<String>, Vec<FlowEvent>) {
    execute_with(flow, requests, &DisabledHost)
}

fn execute_with(
    flow: &Flow,
    requests: &[SavedRequest],
    host: &impl crate::script::ScriptHost,
) -> (FlowSummary, Vec<String>, Vec<FlowEvent>) {
    let server = Server::default();
    let runner = Runner::with_clock(server.clone(), Still::default(), SendOptions::default());
    let mut batch = Batch::new(AppEnvironment {
        id: "e".into(),
        name: "e".into(),
        is_active: true,
        ..AppEnvironment::default()
    });
    let mut events = Vec::new();
    let summary = block_on(run(
        flow,
        &mut batch,
        &runner,
        host,
        &collection(),
        &[],
        requests,
        |_| ready(()),
        |event| events.push(event),
    ));
    let urls = server.urls.borrow().clone();
    (summary, urls, events)
}

#[test]
fn a_request_branches_on_ok_and_fail() {
    let c = collection();
    let requests = [
        request(&c, "a", "http://t/ok"),
        request(&c, "b", "http://t/after-ok"),
        request(&c, "c", "http://t/after-fail"),
        request(&c, "d", "http://t/fail"),
    ];
    let edges = vec![
        edge("a", Port::Ok, "b"),
        edge("a", Port::Fail, "c"),
        edge("d", Port::Ok, "b"),
        edge("d", Port::Fail, "c"),
    ];
    let nodes: Vec<Node> = ["a", "b", "c", "d"].map(request_node).into();
    let (summary, urls, _) = execute(&flow("a", nodes.clone(), edges.clone()), &requests);
    assert_eq!(urls, ["http://t/ok", "http://t/after-ok"]);
    assert_eq!(summary.end, FlowEnd::Finished);
    let (summary, urls, _) = execute(&flow("d", nodes, edges), &requests);
    assert_eq!(urls, ["http://t/fail", "http://t/after-fail"]);
    assert!(summary.passed());
}

#[test]
fn a_failure_with_no_handler_ends_the_flow_failed() {
    let c = collection();
    let requests = [request(&c, "d", "http://t/fail")];
    let (summary, _, _) = execute(&flow("d", vec![request_node("d")], vec![]), &requests);
    assert_eq!(summary.end, FlowEnd::UnhandledFailure { node: "d".into() });
    assert!(!summary.passed());
}

#[test]
fn a_condition_follows_true_or_false_from_the_last_response() {
    let c = collection();
    let requests = [
        request(&c, "a", "http://t/fail"),
        request(&c, "retry", "http://t/retry"),
        request(&c, "fine", "http://t/fine"),
    ];
    let status_is_500 = Check::new(Subject::Status, Op::Equals, "500");
    let nodes = vec![
        request_node("a"),
        node(
            "is500",
            NodeKind::Condition {
                check: status_is_500,
            },
        ),
        request_node("retry"),
        request_node("fine"),
    ];
    let edges = vec![
        edge("a", Port::Fail, "is500"),
        edge("is500", Port::True, "retry"),
        edge("is500", Port::False, "fine"),
    ];
    let (_, urls, _) = execute(&flow("a", nodes, edges), &requests);
    assert_eq!(urls, ["http://t/fail", "http://t/retry"]);
}

#[test]
fn for_each_runs_the_body_once_per_array_item_then_follows_done() {
    let c = collection();
    let requests = [
        request(&c, "item", "http://t/item/{{id}}"),
        request(&c, "after", "http://t/after"),
    ];
    let nodes = vec![
        node(
            "ids",
            NodeKind::SetVariables {
                assignments: vec![Assignment {
                    scope: VariableScope::Environment,
                    name: "ids".into(),
                    template: "[10,20,30]".into(),
                }],
            },
        ),
        node(
            "loop",
            NodeKind::ForEach {
                variable: "ids".into(),
                path: "$".into(),
                item_var: "id".into(),
            },
        ),
        request_node("item"),
        request_node("after"),
        node("end", NodeKind::Stop),
    ];
    let edges = vec![
        edge("ids", Port::Next, "loop"),
        edge("loop", Port::Each, "item"),
        edge("item", Port::Ok, "loop"),
        edge("loop", Port::Done, "after"),
        edge("after", Port::Ok, "end"),
    ];
    let wired = flow("ids", nodes, edges);
    assert!(
        validate(&wired, &requests)
            .iter()
            .all(|p| p.severity != Severity::Error)
    );
    let (summary, urls, _) = execute(&wired, &requests);
    assert_eq!(
        urls,
        [
            "http://t/item/10",
            "http://t/item/20",
            "http://t/item/30",
            "http://t/after"
        ]
    );
    assert_eq!(summary.end, FlowEnd::Stopped);
}

#[test]
fn a_loop_without_for_each_hits_the_step_cap() {
    let nodes = vec![node("wait", NodeKind::Delay { ms: 1 })];
    let edges = vec![edge("wait", Port::Next, "wait")];
    let looping = flow("wait", nodes, edges);
    let (summary, _, _) = execute(&looping, &[]);
    assert_eq!(summary.end, FlowEnd::StepCap);
    assert_eq!(summary.steps, STEP_CAP);
    let problems = validate(&looping, &[]);
    assert!(
        problems
            .iter()
            .any(|p| p.severity == Severity::Error && p.message.contains("loop"))
    );
}

#[test]
fn a_for_each_over_missing_or_non_json_data_fails_clearly() {
    let nodes = vec![node(
        "loop",
        NodeKind::ForEach {
            variable: "nope".into(),
            path: "$".into(),
            item_var: "id".into(),
        },
    )];
    let (summary, _, _) = execute(&flow("loop", nodes, vec![]), &[]);
    assert!(matches!(summary.end, FlowEnd::Error { node: Some(ref n), .. } if n == "loop"));
}

#[test]
fn a_request_its_script_skips_goes_on_through_ok() {
    let c = collection();
    let mut skipped = request(&c, "a", "http://t/ok");
    skipped.pre_request_script = "skip".into();
    let host = crate::script::tests::FakeHost {
        effects: vec![("skip", vec![crate::script::Effect::SkipRequest])],
        ..Default::default()
    };
    let nodes = vec![request_node("a"), node("end", NodeKind::Stop)];
    let flow = flow("a", nodes, vec![edge("a", Port::Ok, "end")]);
    let (summary, urls, _) = execute_with(&flow, &[skipped], &host);
    assert_eq!(summary.end, FlowEnd::Stopped);
    assert!(urls.is_empty());
}

#[test]
fn a_variable_to_set_needs_a_name() {
    let set = |name: &str| NodeKind::SetVariables {
        assignments: vec![Assignment {
            scope: VariableScope::Global,
            name: name.to_owned(),
            template: "1".to_owned(),
        }],
    };
    for (name, expected) in [("a", 0), (" ", 1)] {
        let flow = flow("set", vec![node("set", set(name))], vec![]);
        assert_eq!(validate(&flow, &[]).len(), expected, "{name:?}");
    }
}

#[test]
fn validation_finds_unreachable_nodes_bad_ports_and_duplicate_connections() {
    let c = collection();
    let requests = [request(&c, "a", "http://t/ok")];
    let nodes = vec![request_node("a"), node("orphan", NodeKind::Stop)];
    let edges = vec![
        edge("a", Port::True, "orphan"),
        edge("a", Port::Ok, "orphan"),
        edge("a", Port::Ok, "orphan"),
    ];
    let problems = validate(&flow("a", nodes, edges), &requests);
    let has = |needle: &str| problems.iter().any(|p| p.message.contains(needle));
    assert!(has("port this node does not have"));
    assert!(has("more than one connection"));
    let nodes = vec![request_node("a"), node("lonely", NodeKind::Stop)];
    let problems = validate(&flow("a", nodes, vec![]), &requests);
    assert!(
        problems
            .iter()
            .any(|p| p.severity == Severity::Warning && p.node.as_deref() == Some("lonely"))
    );
    let problems = validate(&flow("a", vec![request_node("a")], vec![]), &[]);
    assert!(
        problems
            .iter()
            .any(|p| p.message.contains("no longer exists"))
    );
}

#[test]
fn a_flow_round_trips_through_json_with_its_layout() {
    let mut positioned = node("a", NodeKind::Delay { ms: 5 });
    positioned.x = 12.5;
    positioned.y = -3.0;
    let original = flow(
        "a",
        vec![positioned, node("end", NodeKind::Stop)],
        vec![edge("a", Port::Next, "end")],
    );
    let text = serde_json::to_string(&original).unwrap();
    assert!(text.contains(r#""type":"delay""#));
    let back: Flow = serde_json::from_str(&text).unwrap();
    assert_eq!(back, original);
}

#[test]
fn a_script_node_can_set_a_variable_the_next_request_uses() {
    use crate::script::tests::{FakeHost, set_env};
    let c = collection();
    let requests = [request(&c, "r", "http://t/{{token}}")];
    let nodes = vec![
        node(
            "s",
            NodeKind::Script {
                source: "set token".into(),
            },
        ),
        request_node("r"),
    ];
    let host = FakeHost {
        effects: vec![("set token", vec![set_env("token", "t0k")])],
        ..FakeHost::default()
    };
    let (summary, urls, _) = execute_with(
        &flow("s", nodes, vec![edge("s", Port::Next, "r")]),
        &requests,
        &host,
    );
    assert_eq!(urls, ["http://t/t0k"]);
    assert!(summary.passed());
}

#[test]
fn a_failing_script_node_ends_the_flow_with_its_message() {
    use crate::script::tests::FakeHost;
    let nodes = vec![node(
        "s",
        NodeKind::Script {
            source: "fail".into(),
        },
    )];
    let (summary, _, _) = execute_with(&flow("s", nodes, vec![]), &[], &FakeHost::default());
    assert!(matches!(summary.end, FlowEnd::Error { ref message, .. } if message.contains("boom")));
}

#[test]
fn a_node_reports_the_variables_it_changed_and_the_answer_it_got() {
    let c = collection();
    let flow = flow(
        "set",
        vec![
            node(
                "set",
                NodeKind::SetVariables {
                    assignments: vec![
                        Assignment {
                            scope: VariableScope::Global,
                            name: "g".into(),
                            template: "1".into(),
                        },
                        Assignment {
                            scope: VariableScope::Environment,
                            name: "e".into(),
                            template: "{{g}}2".into(),
                        },
                    ],
                },
            ),
            request_node("a"),
        ],
        vec![edge("set", Port::Next, "a")],
    );
    let (_, _, events) = execute(&flow, &[request(&c, "a", "http://x.test/a")]);
    let finished: Vec<_> = events
        .into_iter()
        .filter_map(|event| match event {
            FlowEvent::NodeFinished {
                result, changed, ..
            } => Some((result, changed)),
            _ => None,
        })
        .collect();
    let set = |scope, name: &str, value: &str| VariableChange {
        scope,
        name: name.into(),
        value: Some(value.into()),
        secret: false,
    };
    assert_eq!(
        finished[0].1,
        [
            set(VariableScope::Environment, "e", "12"),
            set(VariableScope::Global, "g", "1")
        ]
    );
    assert!(finished[1].1.is_empty());
    let NodeResult::Request(result) = &finished[1].0 else {
        panic!("a request ran");
    };
    assert_eq!(result.response.as_ref().unwrap().body, "{}");
}
