//! What actually goes over the wire. Each test sends to a one-shot server on
//! a free local port that records the raw request.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose};
use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::request::{
    ApiKeyLocation, AuthType, BinaryFile, BodyType, FormField, FormFieldType, HttpMethod, KeyValue,
};
use rustman_core::domain::response::{HttpResponse, MASKED, Redirect, SentHeader, SentRequest};
use rustman_core::run::{Runner, SendOptions};
use rustman_http::{ReqwestTransport, TlsOptions, build_client_with};

struct Captured {
    head: String,
    body: Vec<u8>,
}

impl Captured {
    fn header(&self, name: &str) -> Vec<&str> {
        self.head
            .lines()
            .filter_map(|line| line.split_once(':'))
            .filter(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
            .collect()
    }

    fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The request line's target, e.g. `/a?q=1`.
    fn target(&self) -> &str {
        self.head.split(' ').nth(1).unwrap_or_default()
    }
}

/// How long the test server waits for the client before giving up, so a
/// broken client fails the test instead of hanging the suite.
const SERVER_PATIENCE: Duration = Duration::from_secs(10);

/// Serves one request with `response`, returning the URL to send to and a
/// handle that yields what the client sent.
fn serve_once(response: Vec<u8>) -> (String, JoinHandle<Captured>) {
    let (url, handle) = serve(vec![response]);
    (url, thread::spawn(move || handle.join().unwrap().remove(0)))
}

/// Serves one request per response, in order, on one address.
fn serve(responses: Vec<Vec<u8>>) -> (String, JoinHandle<Vec<Captured>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        responses
            .into_iter()
            .map(|response| answer(&listener, &response))
            .collect()
    });
    (url, handle)
}

fn answer(listener: &TcpListener, response: &[u8]) -> Captured {
    let mut stream = accept_within(listener, SERVER_PATIENCE);
    stream.set_read_timeout(Some(SERVER_PATIENCE)).unwrap();
    let mut raw = Vec::new();
    let mut buf = [0; 8192];
    let head_end = loop {
        let n = stream.read(&mut buf).unwrap();
        assert!(n > 0, "the client closed before sending a request head");
        raw.extend_from_slice(&buf[..n]);
        if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let length = head
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(|v| v.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    while raw.len() < head_end + length {
        let n = stream.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    stream.write_all(response).unwrap();
    let end = raw.len().min(head_end + length);
    Captured {
        head,
        body: raw[head_end..end].to_vec(),
    }
}

fn accept_within(listener: &TcpListener, patience: Duration) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + patience;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                return stream;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("no request arrived: {e}"),
        }
    }
}

fn ok() -> Vec<u8> {
    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_vec()
}

fn post(url: String, body_type: BodyType) -> SavedRequest {
    let mut req = SavedRequest::new_in(String::new(), "test".to_owned());
    req.method = HttpMethod::Post;
    req.url = url;
    req.body_type = body_type;
    req
}

fn field(key: &str, value: &str) -> FormField {
    FormField {
        id: key.to_owned(),
        key: key.to_owned(),
        value: value.to_owned(),
        field_type: FormFieldType::Text,
        enabled: true,
        file_name: None,
        file_data: None,
        mime_type: None,
        description: String::new(),
    }
}

fn file(key: &str, name: &str, bytes: &[u8], mime: &str) -> FormField {
    FormField {
        field_type: FormFieldType::File,
        file_name: Some(name.to_owned()),
        file_data: Some(general_purpose::STANDARD.encode(bytes)),
        mime_type: Some(mime.to_owned()),
        ..field(key, "")
    }
}

async fn send(req: &SavedRequest) -> HttpResponse {
    let transport = ReqwestTransport::new(build_client_with(TlsOptions::default()).unwrap());
    let options = SendOptions {
        timeout: Duration::from_secs(5),
        ..SendOptions::default()
    };
    HttpResponse::from(
        Runner::new(transport, options)
            .execute(req.resolve(None))
            .await,
    )
}

/// Sends `req` and asserts it went through, before anyone joins the server.
async fn send_to_test_server(req: &SavedRequest) -> HttpResponse {
    let response = send(req).await;
    assert_eq!(response.error, None);
    response
}

fn redirect(status: &str, location: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
}

/// A GET carrying a bearer token and an API key row.
fn credentialed(url: String) -> SavedRequest {
    let mut req = post(url, BodyType::None);
    req.method = HttpMethod::Get;
    req.auth_type = AuthType::Bearer;
    "secret".clone_into(&mut req.bearer_token);
    req.headers = vec![KeyValue {
        id: "1".to_owned(),
        key: "X-Api-Key".to_owned(),
        value: "k".to_owned(),
        enabled: true,
        description: String::new(),
    }];
    req
}

#[tokio::test]
async fn a_redirect_to_another_host_carries_none_of_the_request_s_headers() {
    let (landing, landed) = serve_once(ok());
    let (start, first) = serve_once(redirect("302 Found", &format!("{landing}/landing")));

    let response = send_to_test_server(&credentialed(start)).await;

    let first = first.join().unwrap();
    assert_eq!(first.header("x-api-key"), ["k"]);
    assert_eq!(first.header("authorization"), ["Bearer secret"]);
    let landed = landed.join().unwrap();
    assert!(landed.head.starts_with("GET /landing "), "{}", landed.head);
    assert!(landed.header("x-api-key").is_empty(), "{}", landed.head);
    assert!(landed.header("authorization").is_empty(), "{}", landed.head);
    assert_eq!(response.status, 200);
    assert_eq!(
        response.redirects,
        [Redirect {
            status: 302,
            to: format!("{landing}/landing")
        }]
    );
}

#[tokio::test]
async fn a_request_that_does_not_follow_redirects_returns_the_redirect() {
    let (start, first) = serve_once(redirect("302 Found", "/landing"));
    let mut req = credentialed(start);
    req.follow_redirects = Some(false);

    let response = send_to_test_server(&req).await;

    first.join().unwrap();
    assert_eq!(response.status, 302);
    assert!(response.redirects.is_empty());
    let location = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("location"))
        .map(|(_, value)| value.as_str());
    assert_eq!(location, Some("/landing"));
}

#[tokio::test]
async fn a_redirect_loop_stops_after_ten_hops_keeping_same_origin_headers() {
    let (url, server) = serve(vec![redirect("301 Moved Permanently", "/again"); 11]);

    let response = send(&credentialed(url)).await;

    assert_eq!(
        response.error.as_deref(),
        Some("Too many redirects (more than 10)")
    );
    let hops = server.join().unwrap();
    assert_eq!(
        hops[10].header("x-api-key"),
        ["k"],
        "the same origin keeps its headers"
    );
}

#[tokio::test]
async fn multipart_carries_text_and_file_parts() {
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/upload"), BodyType::Multipart);
    req.form_data_fields = vec![
        field("name", "rustman"),
        file("avatar", "avatar.png", b"fake png bytes", "image/png"),
    ];

    send_to_test_server(&req).await;
    let wire = server.join().unwrap();
    assert!(wire.header("content-type")[0].starts_with("multipart/form-data; boundary="));
    let body = wire.body_text();
    assert!(body.contains("name=\"name\"\r\n\r\nrustman\r\n"), "{body}");
    assert!(body.contains("filename=\"avatar.png\""), "{body}");
    assert!(
        body.contains("Content-Type: image/png\r\n\r\nfake png bytes"),
        "{body}"
    );
}

#[tokio::test]
async fn file_parts_keep_their_mime_type() {
    const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/upload"), BodyType::Multipart);
    req.form_data_fields = vec![file("report", "report.xlsx", b"fake xlsx bytes", XLSX)];

    send_to_test_server(&req).await;
    let body = server.join().unwrap().body_text();
    assert!(body.contains(&format!("Content-Type: {XLSX}")), "{body}");
}

#[tokio::test]
async fn url_encoded_forms_are_urlencoded() {
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/login"), BodyType::UrlEncoded);
    req.form_data_fields = vec![field("conta", "sync_dep_1"), field("modulo", "SYNC")];

    send_to_test_server(&req).await;
    let wire = server.join().unwrap();
    assert_eq!(
        wire.header("content-type"),
        ["application/x-www-form-urlencoded"]
    );
    assert_eq!(wire.body_text(), "conta=sync_dep_1&modulo=SYNC");
}

#[tokio::test]
async fn a_text_only_multipart_form_is_still_multipart() {
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/upload"), BodyType::Multipart);
    req.form_data_fields = vec![field("name", "rustman")];

    send_to_test_server(&req).await;
    let wire = server.join().unwrap();
    assert!(wire.header("content-type")[0].starts_with("multipart/form-data; boundary="));
    assert!(
        wire.body_text()
            .contains("name=\"name\"\r\n\r\nrustman\r\n")
    );
}

#[tokio::test]
async fn a_legacy_text_only_form_is_still_sent_urlencoded() {
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/login"), BodyType::FormData);
    req.form_data_fields = vec![field("a", "1")];

    send_to_test_server(&req).await;
    let wire = server.join().unwrap();
    assert_eq!(
        wire.header("content-type"),
        ["application/x-www-form-urlencoded"]
    );
    assert_eq!(wire.body_text(), "a=1");
}

#[tokio::test]
async fn a_binary_body_sends_the_file_bytes_with_its_type() {
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/blob"), BodyType::Binary);
    req.binary_file = BinaryFile {
        file_name: Some("a.bin".into()),
        file_data: Some(general_purpose::STANDARD.encode(b"\x00\x01raw")),
        mime_type: Some("application/pdf".into()),
    };

    send_to_test_server(&req).await;
    let wire = server.join().unwrap();
    assert_eq!(wire.header("content-type"), ["application/pdf"]);
    assert_eq!(wire.body, b"\x00\x01raw");
}

#[tokio::test]
async fn a_binary_body_without_a_file_is_an_error_and_sends_nothing() {
    let req = post("http://127.0.0.1:9/blob".into(), BodyType::Binary);
    let error = send(&req).await.error.unwrap_or_default();
    assert!(error.contains("pick a file"), "{error}");
}

#[tokio::test]
async fn raw_bodies_imply_their_content_type() {
    for (body_type, expected) in [
        (BodyType::Xml, "application/xml"),
        (BodyType::Html, "text/html"),
        (BodyType::JavaScript, "application/javascript"),
    ] {
        let (url, server) = serve_once(ok());
        let mut req = post(url, body_type);
        req.body = "<a/>".to_owned();
        send_to_test_server(&req).await;
        let wire = server.join().unwrap();
        assert_eq!(wire.header("content-type"), [expected]);
        assert_eq!(wire.body_text(), "<a/>");
    }
}

#[tokio::test]
async fn text_bodies_are_sent_as_plain_text() {
    let (url, server) = serve_once(ok());
    let mut req = post(url, BodyType::Text);
    req.body = "hello".to_owned();

    send_to_test_server(&req).await;
    let wire = server.join().unwrap();
    assert_eq!(wire.header("content-type"), ["text/plain"]);
    assert_eq!(wire.body_text(), "hello");
}

fn param(key: &str, value: &str) -> KeyValue {
    KeyValue {
        id: key.to_owned(),
        key: key.to_owned(),
        value: value.to_owned(),
        enabled: true,
        description: String::new(),
    }
}

#[tokio::test]
async fn a_bare_flag_is_sent_without_an_equals_sign() {
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/a?stale=1#top"), BodyType::None);
    req.method = HttpMethod::Get;
    req.params = vec![param("debug", ""), param("", "v"), param("q", "a b")];
    req.auth_type = AuthType::ApiKey;
    "key".clone_into(&mut req.api_key_name);
    "k 1".clone_into(&mut req.api_key_value);
    req.api_key_location = ApiKeyLocation::Query;

    send_to_test_server(&req).await;
    assert_eq!(server.join().unwrap().target(), "/a?debug&=v&q=a+b&key=k+1");
}

#[tokio::test]
async fn a_url_without_params_gets_no_trailing_question_mark() {
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/plain"), BodyType::None);
    req.method = HttpMethod::Get;

    send_to_test_server(&req).await;
    assert_eq!(server.join().unwrap().target(), "/plain");
}

#[tokio::test]
async fn the_url_s_own_query_is_sent_as_written() {
    let (url, server) = serve_once(ok());
    let mut req = post(format!("{url}/a?x=1&flag#top"), BodyType::None);
    req.method = HttpMethod::Get;

    send_to_test_server(&req).await;
    assert_eq!(server.join().unwrap().target(), "/a?x=1&flag");
}

#[tokio::test]
async fn repeated_header_rows_are_all_sent() {
    let (url, server) = serve_once(ok());
    let mut req = post(url, BodyType::None);
    req.headers = ["a", "b"]
        .iter()
        .map(|v| KeyValue {
            id: (*v).to_owned(),
            key: "X-Tag".to_owned(),
            value: (*v).to_owned(),
            enabled: true,
            description: String::new(),
        })
        .collect();

    send_to_test_server(&req).await;
    assert_eq!(server.join().unwrap().header("x-tag"), ["a", "b"]);
}

#[tokio::test]
async fn gzip_responses_are_decoded() {
    // gzip of `{"hello":"world"}`.
    const GZIPPED: [u8; 37] = [
        31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 171, 86, 202, 72, 205, 201, 201, 87, 178, 82, 42, 207,
        47, 202, 73, 81, 170, 5, 0, 209, 65, 9, 216, 17, 0, 0, 0,
    ];
    let mut response = format!(
        "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        GZIPPED.len()
    )
    .into_bytes();
    response.extend_from_slice(&GZIPPED);
    let (url, server) = serve_once(response);
    let mut req = post(url, BodyType::None);
    req.method = HttpMethod::Get;
    req.headers = vec![KeyValue {
        id: "1".to_owned(),
        key: "Accept-Encoding".to_owned(),
        value: "gzip, deflate, br, zstd".to_owned(),
        enabled: true,
        description: String::new(),
    }];

    let response = send_to_test_server(&req).await;
    let wire = server.join().unwrap();
    assert_eq!(wire.header("accept-encoding"), ["gzip, deflate, br, zstd"]);
    assert_eq!(response.body, r#"{"hello":"world"}"#);
    assert_eq!(response.body_size, 17);
    assert_eq!(response.headers["content-encoding"], "gzip");
    assert_eq!(response.headers["content-length"], "37");
}

#[tokio::test]
async fn every_decoded_encoding_is_asked_for_by_default() {
    let (url, server) = serve_once(ok());
    let mut req = post(url, BodyType::None);
    req.method = HttpMethod::Get;

    send_to_test_server(&req).await;
    assert_eq!(
        server.join().unwrap().header("accept-encoding"),
        ["zstd,gzip,deflate,br"]
    );
}

#[tokio::test]
async fn binary_bodies_are_kept_as_bytes() {
    let mut response =
        b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 4\r\nConnection: close\r\n\r\n"
            .to_vec();
    response.extend_from_slice(&[0x89, b'P', 0xff, 0x00]);
    let (url, server) = serve_once(response);
    let mut req = post(url, BodyType::None);
    req.method = HttpMethod::Get;

    let response = send_to_test_server(&req).await;
    server.join().unwrap();
    assert!(response.is_binary);
    assert!(response.body.is_empty());
    assert_eq!(response.body_size, 4);
    assert_eq!(
        response.binary_data.as_deref(),
        Some(&[0x89, b'P', 0xff, 0x00][..])
    );
    assert_eq!(response.headers["content-type"], "image/png");
}

fn ok_saying(body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// With `HTTP_PROXY` set, requests go through the proxy, except to the
/// user's own machine: a proxy can't reach it, and browsers never send
/// loopback through one. The environment is set for a child run of this
/// test only, so no other test sees it.
#[tokio::test]
async fn loopback_skips_the_environment_s_proxy_and_other_hosts_use_it() {
    const CHILD: &str = "RUSTMAN_TEST_PROXY_CHILD";
    let get = |url: String| {
        let mut req = post(url, BodyType::None);
        req.method = HttpMethod::Get;
        req
    };
    if std::env::var_os(CHILD).is_some() {
        let (direct, server) = serve_once(ok_saying("direct"));
        let response = send(&get(format!("{direct}/local"))).await;
        assert_eq!(response.body, "direct", "{:?}", response.error);
        server.join().unwrap();
        let response = send(&get("http://proxied.invalid/remote".to_owned())).await;
        assert_eq!(response.body, "via proxy", "{:?}", response.error);
        return;
    }
    let (proxy, proxied) = serve_once(ok_saying("via proxy"));
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "loopback_skips_the_environment_s_proxy_and_other_hosts_use_it",
            "--exact",
            "--nocapture",
        ])
        .env(CHILD, "1");
    for name in [
        "NO_PROXY",
        "no_proxy",
        "ALL_PROXY",
        "all_proxy",
        "http_proxy",
        "REQUEST_METHOD",
    ] {
        child.env_remove(name);
    }
    child.env("HTTP_PROXY", &proxy);
    let output = child.output().unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{report}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        report.contains("1 passed"),
        "the child ran no test: {report}"
    );
    assert_eq!(
        proxied.join().unwrap().target(),
        "http://proxied.invalid/remote"
    );
}

fn challenge_401(header: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: {header}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
}

const DIGEST_CHALLENGE: &str = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", \
    nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";

fn digest_request(url: &str) -> SavedRequest {
    let mut req = post(format!("{url}/dir/index.html?x=1"), BodyType::None);
    req.method = HttpMethod::Get;
    req.auth_type = AuthType::Digest;
    "Mufasa".clone_into(&mut req.digest.user);
    "Circle Of Life".clone_into(&mut req.digest.pass);
    req
}

#[tokio::test]
async fn digest_answers_the_challenge_with_one_retry() {
    let (url, server) = serve(vec![challenge_401(DIGEST_CHALLENGE), ok()]);
    let response = send_to_test_server(&digest_request(&url)).await;
    let wire = server.join().unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(wire.len(), 2);
    assert!(
        wire[0].header("authorization").is_empty(),
        "the first try sends no credentials"
    );
    let answer = wire[1].header("authorization")[0];
    assert!(
        answer.starts_with("Digest username=\"Mufasa\", realm=\"testrealm@host.com\""),
        "{answer}"
    );
    assert!(answer.contains("uri=\"/dir/index.html?x=1\""), "{answer}");
    assert!(
        answer.contains("qop=auth, nc=00000001, cnonce=\""),
        "{answer}"
    );
    assert!(
        answer.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\""),
        "{answer}"
    );
    assert_eq!(wire[1].target(), "/dir/index.html?x=1");
}

#[tokio::test]
async fn digest_gives_up_after_one_retry_and_ignores_other_schemes() {
    let (url, server) = serve(vec![
        challenge_401(DIGEST_CHALLENGE),
        challenge_401(DIGEST_CHALLENGE),
    ]);
    let response = send_to_test_server(&digest_request(&url)).await;
    assert_eq!(response.status, 401);
    assert_eq!(server.join().unwrap().len(), 2);

    let (url, server) = serve(vec![challenge_401("Basic realm=\"x\"")]);
    let response = send_to_test_server(&digest_request(&url)).await;
    assert_eq!(response.status, 401);
    assert_eq!(server.join().unwrap().len(), 1);
}

#[tokio::test]
async fn digest_without_a_username_sends_nothing_extra() {
    let (url, server) = serve(vec![challenge_401(DIGEST_CHALLENGE)]);
    let mut req = digest_request(&url);
    req.digest.user.clear();
    let response = send_to_test_server(&req).await;
    assert_eq!(response.status, 401);
    assert_eq!(server.join().unwrap().len(), 1);
}

fn signed_request(url: &str, service: &str) -> SavedRequest {
    let mut req = post(format!("{url}/items?b=2&a=1"), BodyType::Json);
    "{\"a\":1}".clone_into(&mut req.body);
    req.auth_type = AuthType::AwsSigV4;
    "AKIDEXAMPLE".clone_into(&mut req.aws_sigv4.access_key);
    "secret".clone_into(&mut req.aws_sigv4.secret_key);
    "us-east-1".clone_into(&mut req.aws_sigv4.region);
    service.clone_into(&mut req.aws_sigv4.service);
    req
}

/// Every header the snapshot lists reached the server with that value.
fn assert_snapshot_matches(sent: &SentRequest, wire: &Captured) {
    for header in &sent.headers {
        assert_eq!(
            wire.header(&header.name),
            [header.value.as_str()],
            "{}",
            header.name
        );
    }
}

fn sent_header<'a>(sent: &'a SentRequest, name: &str) -> &'a SentHeader {
    sent.headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| panic!("{name} missing from {sent:?}"))
}

#[tokio::test]
async fn the_sent_snapshot_is_what_reached_the_server_with_credentials_marked() {
    let (url, server) = serve_once(ok());
    let response = send_to_test_server(&credentialed(url.clone())).await;
    let wire = server.join().unwrap();
    let sent = response.sent.expect("a sent request");
    assert_eq!(sent.method, "GET");
    assert_eq!(sent.url, format!("{url}/"));
    assert_snapshot_matches(&sent, &wire);
    let authorization = sent_header(&sent, "authorization");
    assert!(authorization.secret);
    assert_eq!(authorization.shown(false), MASKED);
    assert_eq!(authorization.shown(true), "Bearer secret");
    assert!(sent_header(&sent, "x-api-key").secret);
    assert!(!sent.raw(false).contains("Bearer secret"));
    assert!(sent.raw(true).contains("authorization: Bearer secret"));
}

#[tokio::test]
async fn the_sent_snapshot_is_the_digest_answer_and_the_signed_request() {
    let (url, server) = serve(vec![challenge_401(DIGEST_CHALLENGE), ok()]);
    let response = send_to_test_server(&digest_request(&url)).await;
    let wire = server.join().unwrap();
    let sent = response.sent.expect("a sent request");
    assert_snapshot_matches(&sent, &wire[1]);
    let answer = sent_header(&sent, "authorization");
    assert!(answer.value.starts_with("Digest username=") && answer.secret);

    let (url, server) = serve_once(ok());
    let response = send_to_test_server(&signed_request(&url, "execute-api")).await;
    let wire = server.join().unwrap();
    let sent = response.sent.expect("a sent request");
    assert_snapshot_matches(&sent, &wire);
    assert!(
        sent_header(&sent, "authorization")
            .value
            .starts_with("AWS4-HMAC-SHA256")
    );
    assert!(!sent_header(&sent, "x-amz-date").secret);
    assert_eq!(sent.body, "{\"a\":1}");
}

#[tokio::test]
async fn a_failed_send_still_carries_what_was_sent() {
    let response = send(&credentialed("http://127.0.0.1:9".to_owned())).await;
    assert!(response.error.is_some());
    let sent = response.sent.expect("a sent request");
    assert_eq!(sent.url, "http://127.0.0.1:9/");
    assert!(sent_header(&sent, "authorization").secret);
}

#[tokio::test]
async fn aws_signature_signs_the_request_as_sent() {
    let (url, server) = serve_once(ok());
    send_to_test_server(&signed_request(&url, "execute-api")).await;
    let wire = server.join().unwrap();
    let authorization = wire.header("authorization")[0];
    assert!(
        authorization.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"),
        "{authorization}"
    );
    assert!(authorization.contains("/us-east-1/execute-api/aws4_request, SignedHeaders=content-type;host;x-amz-date, Signature="));
    let signature = authorization.rsplit("Signature=").next().unwrap();
    assert_eq!(signature.len(), 64);
    assert!(signature.chars().all(|c| c.is_ascii_hexdigit()));
    let date = wire.header("x-amz-date")[0];
    assert_eq!(date.len(), 16);
    assert!(date.ends_with('Z') && date.contains('T'));
    assert!(wire.header("x-amz-content-sha256").is_empty());
    assert_eq!(wire.body_text(), "{\"a\":1}");
}

#[tokio::test]
async fn aws_signature_signs_a_file_upload_only_for_s3() {
    let upload = |url: &str, service: &str| {
        let mut req = signed_request(url, service);
        req.body_type = BodyType::Multipart;
        req.form_data_fields = vec![file("f", "a.txt", b"data", "text/plain")];
        req
    };
    let (url, server) = serve_once(ok());
    send_to_test_server(&upload(&url, "s3")).await;
    let wire = server.join().unwrap();
    assert_eq!(wire.header("x-amz-content-sha256"), ["UNSIGNED-PAYLOAD"]);
    assert!(wire.header("authorization")[0].contains("/s3/aws4_request"));

    let response = send(&upload("http://127.0.0.1:9", "execute-api")).await;
    let error = response.error.unwrap_or_default();
    assert!(error.contains("only for s3"), "{error}");
}

#[tokio::test]
async fn aws_signature_with_a_field_missing_is_an_error_and_sends_nothing() {
    let mut req = signed_request("http://127.0.0.1:9", "iam");
    req.aws_sigv4.region.clear();
    let error = send(&req).await.error.unwrap_or_default();
    assert!(error.contains("needs an access key"), "{error}");
}

#[tokio::test]
async fn cookies_in_a_shared_jar_follow_its_edits_on_the_next_request() {
    use rustman_http::{ClientOptions, CookieJar, try_build_client_with};
    let jar = CookieJar::default();
    let client = try_build_client_with(&ClientOptions {
        cookies: Some(jar.clone()),
        ..ClientOptions::default()
    })
    .unwrap();
    let set = b"HTTP/1.1 200 OK\r\nSet-Cookie: session=abc; Path=/\r\nSet-Cookie: theme=dark; Path=/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec();
    let (url, server) = serve(vec![set, ok(), ok()]);
    let request = SavedRequest {
        url: format!("{url}/a"),
        ..SavedRequest::new_in(String::new(), "test".to_owned())
    };
    let send = |client: reqwest::Client| {
        let request = request.clone();
        async move {
            let options = SendOptions {
                timeout: Duration::from_secs(5),
                ..SendOptions::default()
            };
            let response = HttpResponse::from(
                Runner::new(ReqwestTransport::new(client), options)
                    .execute(request.resolve(None))
                    .await,
            );
            assert_eq!(response.error, None);
        }
    };

    send(client.clone()).await;
    let names: Vec<String> = jar
        .list()
        .into_iter()
        .map(|c| format!("{}={}", c.name, c.value))
        .collect();
    assert_eq!(
        names,
        ["session=abc", "theme=dark"],
        "the server's cookies are in the jar"
    );

    let mut session = jar.list().remove(0);
    session.value = "edited".into();
    jar.put(&session, rustman_core::time::now_millis() / 1000)
        .unwrap();
    jar.remove(&session.domain, "/", "theme");
    send(client.clone()).await;
    jar.clear();
    send(client).await;

    let captured = server.join().unwrap();
    assert_eq!(
        captured[1].header("cookie"),
        ["session=edited"],
        "edited sent, deleted not"
    );
    assert!(
        captured[2].header("cookie").is_empty(),
        "nothing after clearing"
    );
}
