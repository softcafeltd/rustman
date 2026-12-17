//! Sending again over the wire, against a local server that answers each
//! attempt with the next canned response.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::response::HttpResponse;
use rustman_core::retry::{Backoff, Retry, RetryOn};
use rustman_core::run::{Runner, SendOptions};
use rustman_http::{ReqwestTransport, TlsOptions, build_client_with};

fn reply(status: &str, extra: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n")
        .into_bytes()
}

fn serve(responses: Vec<Vec<u8>>) -> (String, JoinHandle<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let mut served = 0;
        for response in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut seen = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).unwrap();
                assert_ne!(read, 0, "the client hung up before finishing its request");
                seen.extend_from_slice(&chunk[..read]);
            }
            stream.write_all(&response).unwrap();
            served += 1;
        }
        served
    });
    (url, handle)
}

fn retry(count: u8, delay_ms: u64) -> Retry {
    Retry {
        count,
        delay_ms,
        backoff: Backoff::Fixed,
        on: RetryOn::default(),
    }
}

async fn send(url: &str, retry: Option<Retry>) -> HttpResponse {
    let transport = ReqwestTransport::new(build_client_with(TlsOptions::default()).unwrap());
    let options = SendOptions {
        timeout: Duration::from_secs(5),
        retry,
        ..SendOptions::default()
    };
    let request = SavedRequest {
        url: format!("{url}/x"),
        ..SavedRequest::new_in(String::new(), "retry".to_owned())
    };
    HttpResponse::from(
        Runner::new(transport, options)
            .execute(request.resolve(None))
            .await,
    )
}

#[tokio::test]
async fn two_server_errors_then_success_passes_on_the_third_attempt() {
    let (url, server) = serve(vec![
        reply("503 Service Unavailable", ""),
        reply("503 Service Unavailable", ""),
        reply("200 OK", ""),
    ]);

    let response = send(&url, Some(retry(3, 0))).await;

    assert_eq!((response.status, response.error), (200, None));
    assert_eq!(response.attempts, 3);
    assert_eq!(server.join().unwrap(), 3);
}

#[tokio::test]
async fn retry_after_sets_the_wait() {
    let (url, server) = serve(vec![
        reply("429 Too Many Requests", "Retry-After: 1\r\n"),
        reply("200 OK", ""),
    ]);

    let started = Instant::now();
    let response = send(&url, Some(retry(2, 0))).await;

    assert_eq!((response.status, response.attempts), (200, 2));
    assert!(
        started.elapsed() >= Duration::from_secs(1),
        "waited {:?}",
        started.elapsed()
    );
    server.join().unwrap();
}

#[tokio::test]
async fn the_last_failure_is_returned_when_every_attempt_fails() {
    let (url, server) = serve(vec![reply("500 Internal Server Error", ""); 3]);

    let response = send(&url, Some(retry(2, 0))).await;

    assert_eq!((response.status, response.attempts), (500, 3));
    assert_eq!(server.join().unwrap(), 3);
}

#[tokio::test]
async fn a_status_the_setting_does_not_name_is_sent_once() {
    let (url, server) = serve(vec![reply("404 Not Found", "")]);

    let response = send(&url, Some(retry(5, 0))).await;

    assert_eq!((response.status, response.attempts), (404, 1));
    assert_eq!(server.join().unwrap(), 1);
}

#[tokio::test]
async fn without_a_setting_a_failure_is_sent_once() {
    let (url, server) = serve(vec![reply("503 Service Unavailable", "")]);

    let response = send(&url, None).await;

    assert_eq!(response.status, 503);
    assert!(response.attempts <= 1);
    assert_eq!(server.join().unwrap(), 1);
}

#[tokio::test]
async fn a_refused_connection_is_retried_and_then_reported() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);

    let response = send(&url, Some(retry(2, 0))).await;

    assert!(response.error.is_some());
    assert_eq!(response.attempts, 3);
}

#[tokio::test]
async fn network_retries_can_be_switched_off() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let mut setting = retry(2, 0);
    setting.on.network = false;

    let response = send(&url, Some(setting)).await;

    assert!(response.error.is_some());
    assert_eq!(response.attempts, 1);
}
