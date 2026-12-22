//! The capture proxy over real loopback connections.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
};
use rustman_core::capture::{
    CallMatch, Capture, HostFilter, MAX_RESPONSE_BODY, MessageSide, PausedMessage, ProxyRule,
    RuleAction, Verdict,
};
use rustman_core::mock::{MockEngine, MockOptions};
use rustman_http::{ClientOptions, try_build_forwarding_client};
use rustman_serve::{
    CertificateAuthority, Interception, ProxyEvent, ProxyServer, Rewrites, generate_ca,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::runtime::Runtime;
use tokio::sync::mpsc::{self, UnboundedReceiver};
use tokio_util::sync::CancellationToken;

const PATIENCE: Duration = Duration::from_secs(20);

struct Proxy {
    runtime: Runtime,
    server: ProxyServer,
    port: u16,
    events: UnboundedReceiver<ProxyEvent>,
    cancel: CancellationToken,
}

impl Proxy {
    fn start(filter: HostFilter) -> Self {
        Self::start_with(filter, &ClientOptions::default())
    }

    fn start_with(filter: HostFilter, options: &ClientOptions) -> Self {
        let runtime = Runtime::new().unwrap();
        let client = try_build_forwarding_client(options).unwrap();
        let server = ProxyServer::new(client, filter);
        let (sender, events) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        runtime.spawn(server.clone().run(0, sender, cancel.clone()));
        let mut proxy = Self {
            runtime,
            server,
            port: 0,
            events,
            cancel,
        };
        let Some(ProxyEvent::Started { port }) = proxy.event() else {
            panic!("the proxy starts")
        };
        proxy.port = port;
        proxy
    }

    fn event(&mut self) -> Option<ProxyEvent> {
        self.runtime.block_on(async {
            tokio::time::timeout(PATIENCE, self.events.recv())
                .await
                .expect("the proxy reports in time")
        })
    }

    fn finished(&mut self) -> Capture {
        loop {
            match self.event() {
                Some(ProxyEvent::Captured(capture)) if capture.finished => return *capture,
                Some(ProxyEvent::Captured(_)) => {}
                other => panic!("no capture came: {other:?}"),
            }
        }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream
    }

    /// A TLS client inside a tunnel to `localhost`, trusting only `ca_pem`.
    fn connect_tls(&self, port: u16, ca_pem: &str) -> StreamOwned<ClientConnection, TcpStream> {
        let mut stream = self.connect();
        write!(
            stream,
            "CONNECT localhost:{port} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
        )
        .unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        assert!(head.starts_with(b"HTTP/1.1 200 "));
        let config = trusting(ca_pem);
        let name = ServerName::try_from("localhost").unwrap();
        let connection = ClientConnection::new(Arc::new(config), name).unwrap();
        StreamOwned::new(connection, stream)
    }

    /// Decrypts `hosts` and returns the certificate its clients must trust.
    fn intercept(&self, hosts: &str) -> String {
        let ca = generate_ca("test", rustman_core::time::now_millis()).unwrap();
        self.server.set_interception(Some(Interception {
            ca: Arc::new(CertificateAuthority::load(&ca).unwrap()),
            hosts: hosts.to_owned(),
        }));
        ca.cert_pem
    }

    fn send(&self, raw: &str) -> String {
        let mut stream = self.connect();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        String::from_utf8_lossy(&answer).into_owned()
    }
}

fn read_request(stream: &mut impl Read) -> String {
    let mut seen = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        let text = String::from_utf8_lossy(&seen).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .to_ascii_lowercase()
                .lines()
                .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok())
                .unwrap_or(0);
            if body.len() >= length {
                return text;
            }
        }
        let count = stream.read(&mut chunk).unwrap();
        assert!(count > 0, "the request ended early: {text}");
        seen.extend_from_slice(&chunk[..count]);
    }
}

/// Answers one connection with `response` and returns the request it got.
fn server(response: Vec<u8>) -> (u16, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream);
        let _ = stream.write_all(&response);
        request
    });
    (port, handle)
}

#[test]
fn an_exchange_is_passed_on_and_captured_with_both_bodies() {
    let (port, server) = server(
        b"HTTP/1.1 201 Created\r\nContent-Length: 7\r\nX-Reply: yes\r\nKeep-Alive: timeout=5\r\nConnection: close\r\n\r\ncreated".to_vec(),
    );
    let mut proxy = Proxy::start(HostFilter::default());
    let answer = proxy.send(&format!(
        "POST http://127.0.0.1:{port}/items?a=1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 5\r\nProxy-Connection: keep-alive\r\nProxy-Authorization: Basic eA==\r\nX-Mine: 1\r\nConnection: close\r\n\r\nhello"
    ));
    assert!(answer.starts_with("HTTP/1.1 201 Created"), "{answer}");
    assert!(answer.contains("x-reply: yes") && answer.ends_with("created"));
    assert!(!answer.contains("timeout=5"), "a header of the other hop");

    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(request.starts_with("post /items?a=1 http/1.1"), "{request}");
    assert!(request.contains("x-mine: 1") && request.ends_with("hello"));
    assert!(!request.contains("proxy-"), "{request}");
    assert!(!request.contains("cookie") && !request.contains("rustman"));

    let capture = proxy.finished();
    assert_eq!(capture.url, format!("http://127.0.0.1:{port}/items?a=1"));
    assert_eq!(
        (capture.method.as_str(), capture.status),
        ("POST", Some(201))
    );
    assert_eq!(capture.request_body.bytes, b"hello");
    assert_eq!(capture.response_body.bytes, b"created");
    assert_eq!(capture.error, None);
    assert!(!capture.tunnel && capture.started_at > 0);
    assert!(
        capture
            .response_headers
            .contains(&("x-reply".into(), "yes".into()))
    );
}

#[test]
fn a_long_body_arrives_whole_and_is_kept_up_to_the_cap() {
    let size = MAX_RESPONSE_BODY + 70_000;
    let mut response =
        format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n")
            .into_bytes();
    response.resize(response.len() + size, b'x');
    let (port, _server) = server(response);
    let mut proxy = Proxy::start(HostFilter::default());
    let answer = proxy.send(&format!(
        "GET http://127.0.0.1:{port}/ HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"
    ));
    let (_, body) = answer.split_once("\r\n\r\n").unwrap();
    assert_eq!(body.len(), size);
    let capture = proxy.finished();
    assert_eq!(capture.response_body.bytes.len(), MAX_RESPONSE_BODY);
    assert_eq!(capture.response_body.size, size as u64);
}

#[test]
fn failures_are_answered_and_captured_and_the_proxy_never_calls_itself() {
    let mut proxy = Proxy::start(HostFilter::default());
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let answer = proxy.send(&format!(
        "GET http://127.0.0.1:{closed}/ HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"
    ));
    assert!(answer.starts_with("HTTP/1.1 502 "), "{answer}");
    let capture = proxy.finished();
    assert!(capture.error.is_some() && capture.status.is_none());

    let own = proxy.port;
    for target in [
        "/".to_owned(),
        format!("http://localhost:{own}/"),
        format!("http://127.0.0.1:{own}/x"),
    ] {
        let answer = proxy.send(&format!(
            "GET {target} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"
        ));
        assert!(answer.starts_with("HTTP/1.1 400 "), "{target}: {answer}");
    }
}

#[test]
fn a_host_the_filter_leaves_out_is_passed_on_unrecorded() {
    let mut proxy = Proxy::start(HostFilter {
        only: String::new(),
        never: "127.0.0.1".into(),
    });
    let ok = || b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec();
    let get = |proxy: &Proxy, path: &str| {
        let (port, _server) = server(ok());
        let answer = proxy.send(&format!(
            "GET http://127.0.0.1:{port}{path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n"
        ));
        assert!(answer.ends_with("ok"), "{answer}");
    };
    get(&proxy, "/hidden");
    proxy.server.set_filter(HostFilter::default());
    get(&proxy, "/seen");
    assert!(proxy.finished().url.ends_with("/seen"));
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../rustman-http/tests/fixtures/tls")
        .join(name)
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

fn tls_server() -> (u16, JoinHandle<String>) {
    let certificates: Vec<_> = CertificateDer::pem_file_iter(fixture("server.pem"))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let key = PrivateKeyDer::from_pem_file(fixture("server.key")).unwrap();
    let config = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certificates, key)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let connection = ServerConnection::new(Arc::new(config)).unwrap();
        let mut stream = StreamOwned::new(connection, stream);
        let request = read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\nsecret")
            .unwrap();
        stream.conn.send_close_notify();
        let _ = stream.flush();
        request
    });
    (port, handle)
}

#[test]
fn a_tls_connection_goes_through_a_tunnel_unread() {
    let (port, server) = tls_server();
    let mut proxy = Proxy::start(HostFilter::default());
    let mut tls = proxy.connect_tls(port, &std::fs::read_to_string(fixture("ca.pem")).unwrap());
    tls.write_all(b"GET /private HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut answer = Vec::new();
    let _ = tls.read_to_end(&mut answer);
    assert!(answer.ends_with(b"secret"));
    assert!(server.join().unwrap().starts_with("GET /private"));
    drop(tls);

    let capture = proxy.finished();
    assert!(capture.tunnel);
    assert_eq!(capture.url, format!("localhost:{port}"));
    assert!(capture.request_body.size > 100 && capture.response_body.size > 100);
    assert!(capture.request_body.bytes.is_empty() && capture.response_body.bytes.is_empty());
}

#[test]
fn a_stop_ends_open_tunnels() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut proxy = Proxy::start(HostFilter::default());
    let mut stream = proxy.connect();
    write!(stream, "CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").unwrap();
    let (_upstream, _) = listener.accept().unwrap();
    let mut head = [0; 12];
    stream.read_exact(&mut head).unwrap();
    proxy.cancel.cancel();
    assert!(proxy.finished().tunnel);
    let mut rest = Vec::new();
    let _ = stream.read_to_end(&mut rest);
    while let Some(event) = proxy.event() {
        if event == ProxyEvent::Stopped {
            return;
        }
    }
    panic!("the proxy reports its end");
}

fn trusting(ca_pem: &str) -> ClientConfig {
    let mut roots = RootCertStore::empty();
    for ca in CertificateDer::pem_slice_iter(ca_pem.as_bytes()) {
        roots.add(ca.unwrap()).unwrap();
    }
    ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth()
}

fn trusting_the_test_server() -> ClientOptions {
    ClientOptions {
        ca_pem: Some(fixture("ca.pem")),
        ..ClientOptions::default()
    }
}

#[test]
fn a_client_that_trusts_the_authority_is_captured_decrypted() {
    let (port, server) = tls_server();
    let mut proxy = Proxy::start_with(HostFilter::default(), &trusting_the_test_server());
    let ca = proxy.intercept("localhost");
    let mut tls = proxy.connect_tls(port, &ca);
    tls.write_all(
        b"POST /private?a=1 HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\nConnection: close\r\n\r\nping",
    )
    .unwrap();
    let mut answer = Vec::new();
    let _ = tls.read_to_end(&mut answer);
    assert!(answer.ends_with(b"secret"));
    assert!(server.join().unwrap().ends_with("ping"));

    let capture = proxy.finished();
    assert!(!capture.tunnel);
    assert_eq!(capture.url, format!("https://localhost:{port}/private?a=1"));
    assert_eq!(capture.request_body.bytes, b"ping");
    assert_eq!(capture.response_body.bytes, b"secret");
}

#[test]
fn a_client_that_refuses_the_certificate_is_left_alone_from_then_on() {
    let (port, _server) = tls_server();
    let mut proxy = Proxy::start(HostFilter::default());
    proxy.intercept("localhost");
    let real_ca = std::fs::read_to_string(fixture("ca.pem")).unwrap();
    let mut refused = proxy.connect_tls(port, &real_ca);
    assert!(refused.write_all(b"GET / HTTP/1.1\r\n\r\n").is_err());
    let _ = refused.flush();
    drop(refused);
    let host = loop {
        match proxy.event() {
            Some(ProxyEvent::InterceptionRefused { host, .. }) => break host,
            Some(ProxyEvent::Captured(_)) => {}
            other => panic!("the host is flagged: {other:?}"),
        }
    };
    assert_eq!(host, format!("localhost:{port}"));
    let capture = proxy.finished();
    assert!(capture.tunnel && capture.error.unwrap().contains("certificate"));

    let mut tls = proxy.connect_tls(port, &real_ca);
    tls.write_all(b"GET /private HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .unwrap();
    let mut answer = Vec::new();
    let _ = tls.read_to_end(&mut answer);
    assert!(answer.ends_with(b"secret"), "the real server answered");
    drop(tls);
    assert!(proxy.finished().error.is_none());
}

#[test]
fn a_server_that_can_t_be_verified_is_not_passed_on() {
    let (port, _server) = tls_server();
    let mut proxy = Proxy::start(HostFilter::default());
    let ca = proxy.intercept("*.other.test, localhost");
    let mut tls = proxy.connect_tls(port, &ca);
    tls.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut answer = Vec::new();
    let _ = tls.read_to_end(&mut answer);
    assert!(answer.starts_with(b"HTTP/1.1 502 "));
    assert!(proxy.finished().error.is_some());
}

/// What a `CONNECT` through `proxy_port` answers to a POST sent over HTTP/2.
async fn post_over_http_2(proxy_port: u16, port: u16, ca_pem: &str) -> Bytes {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", proxy_port))
        .await
        .unwrap();
    let connect = format!("CONNECT localhost:{port} HTTP/1.1\r\nHost: localhost\r\n\r\n");
    stream.write_all(connect.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    let mut config = trusting(ca_pem);
    config.alpn_protocols = vec![b"h2".to_vec()];
    let stream = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("localhost").unwrap(), stream)
        .await
        .unwrap();
    assert_eq!(stream.get_ref().1.alpn_protocol(), Some(&b"h2"[..]));
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
            .await
            .unwrap();
    tokio::spawn(connection);
    let request = hyper::Request::post(format!("https://localhost:{port}/items?b=2"))
        .body(Full::new(Bytes::from_static(b"ping")))
        .unwrap();
    let answer = sender.send_request(request).await.unwrap();
    assert_eq!(answer.status(), 200);
    answer.into_body().collect().await.unwrap().to_bytes()
}

#[test]
fn a_client_that_speaks_http_2_is_captured_too() {
    let (port, server) = tls_server();
    let mut proxy = Proxy::start_with(HostFilter::default(), &trusting_the_test_server());
    let ca = proxy.intercept("localhost");
    let body = proxy
        .runtime
        .block_on(post_over_http_2(proxy.port, port, &ca));
    assert_eq!(body, "secret");
    assert!(
        server
            .join()
            .unwrap()
            .starts_with("POST /items?b=2 HTTP/1.1")
    );
    let capture = proxy.finished();
    assert_eq!(capture.url, format!("https://localhost:{port}/items?b=2"));
    assert_eq!(capture.request_body.bytes, b"ping");
}

fn rule(path: &str, action: RuleAction) -> ProxyRule {
    ProxyRule {
        id: path.to_owned(),
        enabled: true,
        calls: CallMatch {
            path: path.to_owned(),
            ..CallMatch::default()
        },
        action,
    }
}

fn header(side: MessageSide, name: &str, value: Option<&str>) -> RuleAction {
    let name = name.to_owned();
    match value {
        Some(value) => RuleAction::SetHeader {
            side,
            name,
            value: value.to_owned(),
        },
        None => RuleAction::RemoveHeader { side, name },
    }
}

impl Proxy {
    fn with_rules(rules: Vec<ProxyRule>) -> Self {
        let proxy = Self::start(HostFilter::default());
        proxy.server.set_rewrites(Rewrites {
            rules,
            ..Rewrites::default()
        });
        proxy
    }

    /// Sends `raw`, decides at each breakpoint, and returns the answer.
    fn send_deciding(
        &mut self,
        raw: &str,
        mut decide: impl FnMut(PausedMessage) -> Verdict,
    ) -> (String, Capture) {
        let mut stream = self.connect();
        stream.write_all(raw.as_bytes()).unwrap();
        let reading = thread::spawn(move || {
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).unwrap();
            String::from_utf8_lossy(&answer).into_owned()
        });
        let capture = loop {
            match self.event() {
                Some(ProxyEvent::Paused(call)) => {
                    self.server.resume(call.id, decide(call.message));
                }
                Some(ProxyEvent::Captured(capture)) if capture.finished => break *capture,
                Some(ProxyEvent::Captured(_) | ProxyEvent::Resumed(_)) => {}
                other => panic!("no capture came: {other:?}"),
            }
        };
        (reading.join().unwrap(), capture)
    }
}

const ANSWER: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nServer: x\r\nConnection: close\r\n\r\nreal";

fn get(url: &str) -> String {
    format!(
        "GET {url} HTTP/1.1\r\nHost: a.test\r\nAccept-Encoding: gzip\r\nConnection: close\r\n\r\n"
    )
}

#[test]
fn a_call_is_sent_to_another_server_with_its_headers_changed_and_delayed() {
    let (port, server) = server(ANSWER.to_vec());
    let mut proxy = Proxy::with_rules(vec![
        rule(
            "/v1/*",
            RuleAction::MapRemote {
                to: format!("http://127.0.0.1:{port}/v2/*"),
            },
        ),
        rule("", header(MessageSide::Request, "X-Added", Some("yes"))),
        rule("", header(MessageSide::Request, "accept-encoding", None)),
        rule("", header(MessageSide::Response, "Server", None)),
        rule("", header(MessageSide::Response, "X-Seen", Some("1"))),
        rule("", RuleAction::Delay { ms: 150 }),
        rule("/other", RuleAction::Delay { ms: 60_000 }),
    ]);
    let answer = proxy.send(&get("http://nowhere.invalid/v1/items?x=1"));
    assert!(
        answer.ends_with("real") && answer.contains("x-seen: 1"),
        "{answer}"
    );
    assert!(!answer.contains("server: x"), "{answer}");
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(request.starts_with("get /v2/items?x=1 "), "{request}");
    assert!(
        request.contains(&format!("host: 127.0.0.1:{port}")),
        "{request}"
    );
    assert!(request.contains("x-added: yes") && !request.contains("gzip"));

    let capture = proxy.finished();
    assert_eq!(capture.url, "http://nowhere.invalid/v1/items?x=1");
    assert!(capture.timings.total_ms >= 150);
    assert!(capture.note.unwrap().contains("/v2/items?x=1"));
}

#[test]
fn a_call_is_answered_from_a_file() {
    let folder = std::env::temp_dir().join(format!("rustman-map-local-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("answer.json");
    std::fs::write(&path, "{\"a\":1}").unwrap();
    let from = |path: &std::path::Path| {
        vec![rule(
            "",
            RuleAction::MapFile {
                path: path.display().to_string(),
                status: 418,
            },
        )]
    };
    let mut proxy = Proxy::with_rules(from(&path));
    let answer = proxy.send(&get("http://nowhere.invalid/items"));
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(answer.starts_with("HTTP/1.1 418 "), "{answer}");
    assert!(answer.contains("content-type: application/json"));
    assert!(answer.ends_with("{\"a\":1}"));
    let capture = proxy.finished();
    assert_eq!(capture.status, Some(418));
    assert_eq!(capture.response_body.bytes, b"{\"a\":1}");

    let answer = proxy.send(&get("http://nowhere.invalid/items"));
    assert!(
        answer.starts_with("HTTP/1.1 502 "),
        "the file is gone: {answer}"
    );
    assert!(proxy.finished().error.unwrap().contains("answer.json"));
}

#[test]
fn a_call_is_answered_by_a_collection_s_mock() {
    let mut request =
        rustman_core::domain::collection::SavedRequest::new_in("c".into(), "items".into());
    request.url = "{{base_url}}/items/:id".into();
    request.examples = vec![rustman_core::example::SavedExample {
        id: "e".into(),
        name: "ok".into(),
        status: 203,
        status_text: String::new(),
        headers: Vec::new(),
        body: "from the mock".into(),
        saved_at: 0,
        mock: rustman_core::example::ExampleMock::default(),
    }];
    let engine = MockEngine::new(&[request], MockOptions::default());
    let mut proxy = Proxy::with_rules(Vec::new());
    let answer_by = |collection_id: &str| Rewrites {
        rules: vec![rule(
            "",
            RuleAction::MapMock {
                collection_id: collection_id.into(),
            },
        )],
        mocks: [("c".to_owned(), Arc::new(engine.clone()))].into(),
    };
    proxy.server.set_rewrites(answer_by("c"));
    let answer = proxy.send(&get("http://nowhere.invalid/items/7"));
    assert!(answer.starts_with("HTTP/1.1 203 "), "{answer}");
    assert!(answer.ends_with("from the mock"));
    assert_eq!(proxy.finished().status, Some(203));
    proxy.server.set_rewrites(answer_by("gone"));
    let answer = proxy.send(&get("http://nowhere.invalid/items/7"));
    assert!(answer.starts_with("HTTP/1.1 502 "), "{answer}");
}

fn breakpoint(request: bool, response: bool) -> Vec<ProxyRule> {
    vec![rule("", RuleAction::Breakpoint { request, response })]
}

#[test]
fn a_request_and_its_answer_are_edited_at_breakpoints() {
    let (port, server) = server(ANSWER.to_vec());
    let mut proxy = Proxy::with_rules(breakpoint(true, true));
    let raw = "POST http://nowhere.invalid/items HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\nConnection: close\r\n\r\nold";
    let (answer, capture) = proxy.send_deciding(raw, |mut message| {
        if message.status.is_some() {
            assert_eq!((message.status, &*message.body), (Some(200), &b"real"[..]));
            message.status = Some(500);
            message.headers.push(("X-Edited".into(), "1".into()));
        } else {
            assert_eq!((&*message.method, &*message.body), ("POST", &b"old"[..]));
            message.method = "PUT".into();
            message.url = format!("http://127.0.0.1:{port}/edited");
        }
        message.body = b"longer than before".to_vec();
        Verdict::ContinueWith(Box::new(message))
    });
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(request.starts_with("put /edited "), "{request}");
    assert!(
        request.contains("content-length: 18") && request.contains("accept-encoding: identity")
    );
    assert!(request.ends_with("longer than before"));
    assert!(answer.starts_with("HTTP/1.1 500 "), "{answer}");
    assert!(answer.contains("content-length: 18") && answer.contains("x-edited: 1"));
    assert!(answer.ends_with("longer than before"));

    assert_eq!(
        (&*capture.method, &*capture.request_body.bytes),
        ("POST", &b"old"[..])
    );
    assert_eq!(capture.status, Some(500));
    assert_eq!(capture.response_body.bytes, b"longer than before");
    assert!(capture.note.unwrap().contains("response edited"));
}

#[test]
fn a_paused_call_goes_on_unchanged_or_is_aborted() {
    let (port, server) = server(ANSWER.to_vec());
    let mut proxy = Proxy::with_rules(breakpoint(true, true));
    let url = format!("http://127.0.0.1:{port}/x");
    let (answer, capture) = proxy.send_deciding(&get(&url), |_| Verdict::Continue);
    assert!(
        answer.ends_with("real") && answer.contains("server: x"),
        "{answer}"
    );
    assert!(server.join().unwrap().starts_with("GET /x "));
    assert_eq!((capture.status, capture.note), (Some(200), None));

    let (answer, capture) = proxy.send_deciding(&get(&url), |_| Verdict::Abort);
    assert!(answer.starts_with("HTTP/1.1 502 "), "{answer}");
    assert!(capture.error.unwrap().contains("Aborted"));
}

#[test]
fn a_rule_changes_a_decrypted_call() {
    let (port, server) = tls_server();
    let mut proxy = Proxy::start_with(HostFilter::default(), &trusting_the_test_server());
    proxy.server.set_rewrites(Rewrites {
        rules: vec![rule(
            "/private",
            header(
                MessageSide::Request,
                "Authorization",
                Some("Bearer swapped"),
            ),
        )],
        ..Rewrites::default()
    });
    let ca = proxy.intercept("localhost");
    let mut tls = proxy.connect_tls(port, &ca);
    tls.write_all(b"GET /private HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer own\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut answer = Vec::new();
    let _ = tls.read_to_end(&mut answer);
    assert!(answer.ends_with(b"secret"));
    let request = server.join().unwrap();
    assert!(request.contains("Bearer swapped") && !request.contains("Bearer own"));
    assert!(proxy.finished().note.unwrap().contains("Authorization"));
}
