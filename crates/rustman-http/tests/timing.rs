//! Where a request's time goes, against a local keep-alive server.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::response::HttpResponse;
use rustman_core::run::{Runner, SendOptions};
use rustman_http::{ReqwestTransport, TlsOptions, build_client_with};

fn keep_alive_server(requests: usize) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut seen = Vec::new();
        let mut chunk = [0_u8; 1024];
        for _ in 0..requests {
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).unwrap();
                assert_ne!(read, 0, "the client hung up early");
                seen.extend_from_slice(&chunk[..read]);
            }
            seen.clear();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                .unwrap();
        }
    });
    port
}

async fn get(runner: &Runner<ReqwestTransport>, url: &str) -> HttpResponse {
    let request = SavedRequest {
        url: url.to_owned(),
        ..SavedRequest::new_in(String::new(), "timing".to_owned())
    };
    HttpResponse::from(runner.execute(request.resolve(None)).await)
}

#[tokio::test]
async fn a_new_connection_reports_dns_and_connect_and_a_reused_one_does_not() {
    let port = keep_alive_server(2);
    let transport = ReqwestTransport::new(build_client_with(TlsOptions::default()).unwrap());
    let runner = Runner::new(transport, SendOptions::default());
    let url = format!("http://localhost:{port}/x");

    let first = get(&runner, &url).await;
    let second = get(&runner, &url).await;

    assert_eq!((first.status, first.error.as_deref()), (200, None));
    let first = first.timings.expect("first request is timed");
    assert!(first.dns_us.is_some(), "a host name is resolved: {first:?}");
    assert!(
        first.connect_us.is_some(),
        "a new connection is opened: {first:?}"
    );
    let second = second.timings.expect("second request is timed");
    assert_eq!((second.dns_us, second.connect_us), (None, None));
}
