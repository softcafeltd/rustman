//! gRPC calls against a server that writes raw HTTP/2 messages, described by
//! reflection or by a `.proto` file.
#![cfg(feature = "grpc")]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::grpc::GrpcSource;
use rustman_core::domain::protocol::Protocol;
use rustman_core::domain::request::{AuthType, BodyType, KeyValue};
use rustman_core::run::{HttpTransport as _, Response, SendOptions, TransportError};
use rustman_http::grpc::GrpcClient;
use rustman_http::{ClientOptions, ReqwestTransport, try_build_client_with};
use rustman_testkit::grpc::{V1, V1_ALPHA, serve, shop, shop_proto};
use tokio::net::TcpListener;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn call(address: &str, message: &str) -> SavedRequest {
    let mut request = SavedRequest::new_in(String::new(), "call".into());
    request.protocol = Protocol::Grpc;
    request.url = address.into();
    request.body_type = BodyType::Json;
    request.body = message.into();
    request.protocol_options.grpc.method = "shop.v1.Shop/GetItem".into();
    request
}

fn transport(options: ClientOptions) -> ReqwestTransport {
    ReqwestTransport::new(try_build_client_with(&ClientOptions::default()).unwrap())
        .with_grpc(GrpcClient::new(options))
}

async fn send(request: &SavedRequest) -> Result<Response, TransportError> {
    let options = SendOptions {
        timeout: Duration::from_secs(10),
        ..SendOptions::default()
    };
    transport(ClientOptions::default())
        .send(request.resolve(None), &options)
        .await
}

fn json(response: &Response) -> serde_json::Value {
    serde_json::from_slice(&response.body).unwrap()
}

#[tokio::test]
async fn a_call_described_by_reflection_sends_metadata_and_reads_the_reply() {
    for reflection in [V1, V1_ALPHA] {
        let (address, connections) = shop(reflection).await;
        let mut request = call(&address, r#"{"id": "{{id}}"}"#);
        request.headers = vec![KeyValue {
            key: "X-Tenant".into(),
            value: "blue".into(),
            ..KeyValue::new_empty()
        }];
        request.auth_type = AuthType::Bearer;
        request.bearer_token = "t0k".into();
        let env = AppEnvironment {
            variables: [("id".to_owned(), "a1".to_owned())].into_iter().collect(),
            ..AppEnvironment::default()
        };
        let transport = transport(ClientOptions::default());
        for _ in 0..2 {
            let resolved = request.resolve(Some(&env));
            let sent = transport.send(resolved, &SendOptions::default()).await;
            let response = sent.unwrap();
            assert_eq!((response.status, response.reason.as_str()), (200, "OK"));
            let expected = serde_json::json!({
                "id": "a1",
                "name": "Bearer t0k",
                "tenant": "blue",
                "price": {"currency": "EUR", "units": "5"},
                "tags": [],
            });
            assert_eq!(json(&response), expected);
            assert_eq!(response.headers.get("x-server"), Some("shop"));
            let grpc = response.grpc.unwrap();
            assert_eq!(grpc.code, 0);
            let took = ("x-took".to_owned(), "3".to_owned());
            assert!(grpc.trailers.contains(&took));
            let sent = response.sent.unwrap();
            assert!(sent.url.ends_with("/shop.v1.Shop/GetItem"));
            assert!(
                sent.headers
                    .iter()
                    .any(|h| h.secret && h.value == "Bearer t0k")
            );
        }
        assert_eq!(connections.load(Ordering::Relaxed), 1);
    }
}

#[tokio::test]
async fn a_failed_call_tells_its_status_and_details() {
    let (address, _) = shop(V1).await;
    let response = send(&call(&address, "{}")).await.unwrap();
    assert_eq!(response.status, 400);
    assert_eq!(response.reason, "INVALID_ARGUMENT");
    assert_eq!(response.grpc.as_ref().unwrap().code, 3);
    let expected = serde_json::json!({
        "code": 3,
        "status": "INVALID_ARGUMENT",
        "message": "id is empty",
        "details": [{
            "@type": "type.example/google.rpc.BadRequest",
            "fieldViolations": [{"field": "id", "description": "must not be empty"}],
        }],
    });
    assert_eq!(json(&response), expected);
}

#[tokio::test]
async fn a_call_that_takes_too_long_ends_with_deadline_exceeded() {
    let (address, _) = shop(V1).await;
    let mut request = call(&address, r#"{"id": "slow"}"#);
    request.protocol_options.grpc.source = GrpcSource::Files;
    request.protocol_options.grpc.files = vec![shop_proto().display().to_string()];
    let options = SendOptions {
        timeout: Duration::from_millis(400),
        ..SendOptions::default()
    };
    let transport = transport(ClientOptions::default());
    let sent = transport.send(request.resolve(None), &options).await;
    let response = sent.unwrap();
    assert_eq!(response.reason, "DEADLINE_EXCEEDED");
    assert_eq!(response.grpc.unwrap().code, 4);
}

#[tokio::test]
async fn methods_come_with_a_message_that_can_be_sent() {
    let (address, _) = shop(V1).await;
    let mut request = call(&address, "");
    let client = GrpcClient::new(ClientOptions::default());
    let options = SendOptions::default();
    let resolved = request.resolve(None);
    let described = client.methods(&resolved, &options).await.unwrap();
    let paths: Vec<_> = described.iter().map(|m| m.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "shop.v1.Shop/GetItem",
            "shop.v1.Shop/Watch",
            "shop.v1.Shop/Chat"
        ]
    );
    assert!(described[1].is_server_streaming && !described[1].is_client_streaming);

    request.protocol_options.grpc.source = GrpcSource::Files;
    request.protocol_options.grpc.files = vec![shop_proto().display().to_string()];
    let resolved = request.resolve(None);
    let from_files = client.methods(&resolved, &options).await.unwrap();
    assert_eq!(from_files, described);

    request.body.clone_from(&described[0].template);
    let answered = send(&request).await.unwrap();
    assert!(answered.grpc.is_some());
}

#[tokio::test]
async fn what_can_t_be_called_says_why() {
    let (address, _) = shop(V1).await;
    let with = |change: fn(&mut SavedRequest)| {
        let mut request = call(&address, r#"{"id": "a"}"#);
        change(&mut request);
        request
    };
    let cases = [
        (
            with(|r| r.body = r#"{"nope": 1}"#.into()),
            "shop.v1.GetItemRequest",
        ),
        (with(|r| r.body = "{} {}".into()), "shop.v1.GetItemRequest"),
        (
            with(|r| r.protocol_options.grpc.method = "a.B/C".into()),
            "a.B/C",
        ),
        (
            with(|r| r.protocol_options.grpc.method.clear()),
            "Choose the method",
        ),
        (with(|r| r.auth_type = AuthType::Digest), "Digest auth"),
        (with(|r| r.url = "ftp://h".into()), "ftp://"),
        (with(|r| r.url = "localhost:1".into()), "Can't reach"),
        (
            with(|r| r.protocol_options.grpc.source = GrpcSource::Files),
            "Add the .proto file",
        ),
    ];
    for (request, reason) in cases {
        let error = send(&request).await.unwrap_err().to_string();
        assert!(error.contains(reason), "{reason}: {error}");
    }
}

#[tokio::test]
async fn an_encrypted_call_needs_a_trusted_certificate() {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let chain = CertificateDer::pem_file_iter(fixture("tls/server.pem"))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let key = PrivateKeyDer::from_pem_file(fixture("tls/server.key")).unwrap();
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    config.alpn_protocols = vec![b"h2".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            if let Ok(tls) = acceptor.accept(tcp).await {
                tokio::spawn(serve(tls, V1));
            }
        }
    });
    let request = call(&format!("grpcs://localhost:{port}"), r#"{"id": "a"}"#);
    assert!(send(&request).await.is_err());
    let trusting = transport(ClientOptions {
        ca_pem: Some(fixture("tls/ca.pem")),
        ..ClientOptions::default()
    });
    let options = SendOptions::default();
    let sent = trusting.send(request.resolve(None), &options);
    assert_eq!(sent.await.unwrap().grpc.unwrap().code, 0);
}
