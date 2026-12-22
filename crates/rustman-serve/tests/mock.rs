//! The mock server over real loopback connections.

use std::time::{Duration, Instant};

use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::request::HttpMethod;
use rustman_core::example::{ExampleMock, SavedExample};
use rustman_core::mock::{Latency, MockEngine, MockOptions};
use rustman_serve::{MAX_BODY, MockServer, ServeEvent};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

fn example(name: &str, status: u16, body: &str) -> SavedExample {
    SavedExample {
        id: format!("ex-{name}"),
        name: name.into(),
        status,
        status_text: String::new(),
        headers: vec![("X-From".into(), name.into())],
        body: body.into(),
        saved_at: 0,
        mock: ExampleMock::default(),
    }
}

fn request(id: &str, method: HttpMethod, url: &str, examples: Vec<SavedExample>) -> SavedRequest {
    let mut request = SavedRequest::new_in("c".into(), id.to_uppercase());
    request.id = id.into();
    request.method = method;
    request.url = url.into();
    request.examples = examples;
    request
}

fn users() -> Vec<SavedRequest> {
    vec![
        request(
            "get-user",
            HttpMethod::Get,
            "{{base}}/users/{{id}}",
            vec![
                example("found", 200, r#"{"id":1}"#),
                example("gone", 404, r#"{"error":"gone"}"#),
            ],
        ),
        request(
            "delete-user",
            HttpMethod::Delete,
            "{{base}}/users/{{id}}",
            vec![example("deleted", 204, "ignored")],
        ),
        request("add-user", HttpMethod::Post, "{{base}}/users", vec![]),
    ]
}

struct Running {
    port: u16,
    server: MockServer,
    events: mpsc::Receiver<ServeEvent>,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

async fn start(options: MockOptions) -> Running {
    let server = MockServer::new(MockEngine::new(&users(), options));
    let (sender, mut events) = mpsc::channel(64);
    let cancel = CancellationToken::new();
    let task = tokio::spawn(server.clone().run(0, sender, cancel.clone()));
    let Some(ServeEvent::Started { port }) = events.recv().await else {
        panic!("the server starts")
    };
    Running {
        port,
        server,
        events,
        cancel,
        task,
    }
}

async fn send_raw(port: u16, raw: &[u8]) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(raw).await.unwrap();
    let mut answer = Vec::new();
    let read = stream.read_to_end(&mut answer);
    let _ = tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .expect("the server answers and closes");
    String::from_utf8_lossy(&answer).into_owned()
}

async fn send(port: u16, method: &str, path: &str, headers: &str) -> String {
    let raw = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{headers}\r\n"
    );
    send_raw(port, raw.as_bytes()).await
}

#[tokio::test]
async fn a_call_is_matched_by_method_and_path_and_reported() {
    let mut mock = start(MockOptions::default()).await;
    let found = send(mock.port, "GET", "/users/1?full=1", "").await;
    assert!(found.starts_with("HTTP/1.1 200 "), "{found}");
    assert!(found.contains("x-from: found") && found.ends_with(r#"{"id":1}"#));
    let Some(ServeEvent::Hit {
        method,
        path,
        matched,
        status,
        ..
    }) = mock.events.recv().await
    else {
        panic!("a hit is reported")
    };
    assert_eq!((method.as_str(), path.as_str()), ("GET", "/users/1?full=1"));
    assert_eq!(matched, Some(("get-user".into(), Some("ex-found".into()))));
    assert_eq!(status, 200);

    let deleted = send(mock.port, "DELETE", "/users/1", "").await;
    assert!(deleted.starts_with("HTTP/1.1 204 ") && deleted.ends_with("\r\n\r\n"));
}

#[tokio::test]
async fn headers_pick_the_example() {
    let mock = start(MockOptions::default()).await;
    for header in [
        "x-mock-response-name: gone\r\n",
        "x-mock-response-code: 404\r\n",
    ] {
        let answer = send(mock.port, "GET", "/users/1", header).await;
        assert!(answer.starts_with("HTTP/1.1 404 "), "{answer}");
        assert!(answer.ends_with(r#"{"error":"gone"}"#));
    }
}

#[tokio::test]
async fn a_miss_is_a_404_naming_the_nearest_routes() {
    let mock = start(MockOptions::default()).await;
    let answer = send(mock.port, "PUT", "/users/1", "").await;
    assert!(answer.starts_with("HTTP/1.1 404 "));
    assert!(answer.contains("No request matches PUT /users/1"));
    assert!(answer.contains(r#""path":"/users/{{id}}""#), "{answer}");
    let empty = send(mock.port, "POST", "/users", "Content-Length: 0\r\n").await;
    assert!(empty.starts_with("HTTP/1.1 501 "));
}

#[tokio::test]
async fn a_browser_preflight_is_answered() {
    let mock = start(MockOptions::default()).await;
    let headers = "Origin: http://localhost:3000\r\nAccess-Control-Request-Method: PUT\r\n";
    let answer = send(mock.port, "OPTIONS", "/users/1", headers).await;
    assert!(answer.starts_with("HTTP/1.1 204 "));
    assert!(answer.contains("access-control-allow-origin: *"));
    assert!(answer.contains("access-control-allow-methods: GET, "));
}

#[tokio::test]
async fn the_latency_is_waited_and_a_new_collection_takes_over() {
    let mock = start(MockOptions {
        latency: Latency {
            min_ms: 150,
            max_ms: 150,
        },
        ..MockOptions::default()
    })
    .await;
    let started = Instant::now();
    send(mock.port, "GET", "/users/1", "").await;
    assert!(started.elapsed() >= Duration::from_millis(150));

    let orders = request(
        "orders",
        HttpMethod::Get,
        "{{base}}/orders",
        vec![example("all", 200, "[]")],
    );
    mock.server
        .replace(MockEngine::new(&[orders], MockOptions::default()));
    assert!(
        send(mock.port, "GET", "/orders", "")
            .await
            .starts_with("HTTP/1.1 200 ")
    );
    assert!(
        send(mock.port, "GET", "/users/1", "")
            .await
            .starts_with("HTTP/1.1 404 ")
    );
}

#[tokio::test]
async fn nonsense_and_a_body_over_the_limit_do_not_stop_the_server() {
    let mock = start(MockOptions::default()).await;
    let _ = send_raw(mock.port, b"\x00\xff nonsense\r\n\r\n").await;
    let too_long = format!("Content-Length: {}\r\n", MAX_BODY + 1);
    let answer = send(mock.port, "POST", "/users", &too_long).await;
    assert!(answer.starts_with("HTTP/1.1 413 "), "{answer}");
    assert!(
        send(mock.port, "GET", "/users/1", "")
            .await
            .starts_with("HTTP/1.1 200 ")
    );
}

#[tokio::test]
async fn a_stop_frees_the_port_even_with_a_connection_open() {
    let mut mock = start(MockOptions::default()).await;
    let _idle = TcpStream::connect(("127.0.0.1", mock.port)).await.unwrap();
    mock.cancel.cancel();
    tokio::time::timeout(Duration::from_secs(10), mock.task)
        .await
        .expect("it stops")
        .unwrap();
    assert_eq!(mock.events.recv().await, Some(ServeEvent::Stopped));
    std::net::TcpListener::bind(("127.0.0.1", mock.port)).expect("the port is free");
}

#[tokio::test]
async fn a_port_in_use_is_reported() {
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let (sender, mut events) = mpsc::channel(4);
    MockServer::default()
        .run(port, sender, CancellationToken::new())
        .await;
    assert_eq!(
        events.recv().await,
        Some(ServeEvent::Failed(format!(
            "Port {port} is already in use by another program"
        )))
    );
}

#[tokio::test]
async fn the_petstore_specs_are_served_with_bodies_that_match_them() {
    use rustman_core::contract::{Contract, ContractHandle, Observed, operations};

    for (name, spec) in [
        (
            "OpenAPI 3",
            include_str!("../../rustman-formats/tests/fixtures/petstore-oas3.json"),
        ),
        (
            "Swagger 2",
            include_str!("../../rustman-formats/tests/fixtures/petstore-swagger2.json"),
        ),
    ] {
        let (format, doc) = rustman_formats::import::swagger::read_spec(spec).unwrap();
        let contract = Contract::new(format, doc.clone());
        let mock = start(MockOptions::default()).await;
        mock.server.replace(
            MockEngine::new(&[], MockOptions::default())
                .with_contract(ContractHandle::new(contract.clone())),
        );
        let all = operations(&doc);
        assert!(all.len() > 2, "{name}: {all:?}");
        for (method, template) in all {
            let path: Vec<&str> = template
                .split('/')
                .map(|part| if part.starts_with('{') { "1" } else { part })
                .collect();
            let path = path.join("/");
            let answer = send(mock.port, &method, &path, "Content-Length: 0\r\n").await;
            let (head, body) = answer.split_once("\r\n\r\n").unwrap();
            let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
            let content_type = head
                .lines()
                .find_map(|line| line.strip_prefix("content-type: "));
            let results = contract.check(Observed {
                method: &method,
                url: &path,
                status,
                content_type,
                body,
            });
            assert!(
                results.iter().all(|result| result.passed),
                "{name} {method} {path}: {results:?}\n{answer}"
            );
        }
    }
}
