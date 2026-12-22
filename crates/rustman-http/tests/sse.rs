//! Event streams over a real connection to a local server.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use rustman_core::domain::collection::SavedRequest;
use rustman_core::run::{HttpTransport, Response, SendOptions, TransportError};
use rustman_http::{EventSink, ReqwestTransport, StreamUpdate, TlsOptions, build_client_with};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const PATIENCE: Duration = Duration::from_secs(10);
const HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\
                    Connection: close\r\n\r\n";

/// Runs `script` on the first connection once its request head was read.
fn serve<T: Send + 'static>(
    script: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> (String, Receiver<T>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/events", listener.local_addr().unwrap());
    let (done, result) = channel();
    thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
        let _ = done.send(script(stream));
    });
    (url, result)
}

struct Streaming {
    updates: mpsc::Receiver<StreamUpdate>,
    stop: CancellationToken,
    response: tokio::task::JoinHandle<Result<Response, TransportError>>,
}

fn open(url: String, limit: Duration) -> Streaming {
    let (sender, updates) = mpsc::channel(8);
    let stop = CancellationToken::new();
    let sink = EventSink {
        updates: sender,
        stop: stop.clone(),
    };
    let client = build_client_with(TlsOptions::default()).unwrap();
    let transport = ReqwestTransport::new(client).with_events(sink);
    let response = tokio::spawn(async move {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.url = url;
        let options = SendOptions {
            timeout: limit,
            ..SendOptions::default()
        };
        transport.send(request.resolve(None), &options).await
    });
    Streaming {
        updates,
        stop,
        response,
    }
}

impl Streaming {
    async fn next(&mut self) -> StreamUpdate {
        timeout(PATIENCE, self.updates.recv())
            .await
            .unwrap()
            .unwrap()
    }

    async fn data(&mut self) -> Vec<String> {
        match self.next().await {
            StreamUpdate::Events(events) => events.into_iter().map(|e| e.event.data).collect(),
            other => panic!("expected events, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn events_arrive_while_the_stream_is_open_and_stop_closes_the_connection() {
    let (more, wait) = channel::<()>();
    let (url, closed) = serve(move |mut stream| {
        write!(stream, "{HEAD}data: 1\n\n").unwrap();
        wait.recv_timeout(PATIENCE).unwrap();
        thread::sleep(Duration::from_millis(700));
        write!(stream, "event: tick\ndata: 2\n\n").unwrap();
        matches!(stream.read(&mut [0; 16]), Ok(0) | Err(_))
    });
    let mut live = open(url, Duration::from_millis(500));
    let opened = StreamUpdate::Opened {
        status: 200,
        reason: "OK".into(),
    };
    assert_eq!(live.next().await, opened);
    assert_eq!(live.data().await, ["1"]);
    more.send(()).unwrap();
    assert_eq!(live.data().await, ["2"], "past the timeout");

    live.stop.cancel();
    let response = timeout(PATIENCE, live.response)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(response.body, b"data: 1\n\nevent: tick\ndata: 2\n\n");
    assert!(!response.truncated && response.sent.is_some());
    assert_eq!(closed.recv_timeout(PATIENCE), Ok(true));
}

#[tokio::test]
async fn a_connection_that_breaks_keeps_the_events_it_brought() {
    let (url, _) = serve(|mut stream| {
        let head = HEAD.replace("Connection: close", "Transfer-Encoding: chunked");
        write!(stream, "{head}9\r\ndata: 1\n\n\r\n").unwrap();
    });
    let mut live = open(url, PATIENCE);
    live.next().await;
    assert_eq!(live.data().await, ["1"]);
    assert!(matches!(live.next().await, StreamUpdate::Broken(_)));
    let response = timeout(PATIENCE, live.response)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(response.body, b"data: 1\n\n");
}

#[tokio::test]
async fn an_ordinary_response_is_not_streamed_and_still_times_out() {
    let (url, _) = serve(|mut stream| {
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
    });
    let mut live = open(url, PATIENCE);
    let response = timeout(PATIENCE, live.response)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(response.body, b"ok");
    assert_eq!(live.updates.recv().await, None);

    let (url, _) = serve(|mut stream| {
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\no").unwrap();
        let _ = stream.read(&mut [0; 16]);
    });
    let live = open(url, Duration::from_millis(200));
    let error = timeout(PATIENCE, live.response)
        .await
        .unwrap()
        .unwrap()
        .unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error}");
}
