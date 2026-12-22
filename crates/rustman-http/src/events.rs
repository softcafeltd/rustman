//! Event streams (`text/event-stream`), handed on while they arrive.

use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::TryStreamExt;
use reqwest::header::CONTENT_TYPE;
use rustman_core::domain::headers::Headers;
use rustman_core::run::{BodySize, Response};
use rustman_core::sse::{self, SseEvent, SseParser};
use rustman_core::time::now_millis;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::mpsc;
use tokio_util::io::StreamReader;
use tokio_util::sync::CancellationToken;

use crate::grpc::Outbox;
use crate::response::{self, Encoding};

/// Events of one stream that are kept; older ones make room for new ones.
pub const MAX_EVENTS: usize = 10_000;
const READ_CHUNK: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedEvent {
    /// When it arrived, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    pub event: SseEvent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamUpdate {
    Opened {
        status: u16,
        reason: String,
    },
    /// A gRPC call that streams starts. The outbox is there when the method
    /// takes a stream of messages.
    Calling {
        outbox: Option<Outbox>,
    },
    Events(Vec<ReceivedEvent>),
    /// The connection broke before the server ended the stream.
    Broken(String),
}

/// Where the events of a streamed response go, and what ends it early.
#[derive(Debug, Clone)]
pub struct EventSink {
    pub updates: mpsc::Sender<StreamUpdate>,
    pub stop: CancellationToken,
}

pub(crate) fn is_event_stream(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(sse::is_event_stream)
}

/// Reads events until the stream ends or is stopped. The body is the stream
/// as received, or its newest events when that is more than `limit` bytes.
pub(crate) async fn read(response: reqwest::Response, sink: &EventSink, limit: usize) -> Response {
    let status = response.status();
    let reason = status.canonical_reason().unwrap_or_default().to_owned();
    let headers: Headers = response::headers(&response);
    let wire = Arc::new(AtomicUsize::new(0));
    let mut reader = decoded(response, Arc::clone(&wire));
    let mut kept = Kept::new(limit);
    let mut decoded_bytes = 0;

    let reading = async {
        let _ = sink
            .updates
            .send(StreamUpdate::Opened {
                status: status.as_u16(),
                reason: reason.clone(),
            })
            .await;
        let mut parser = SseParser::with_limit(limit);
        let mut chunk = vec![0; READ_CHUNK];
        loop {
            let read = match reader.read(&mut chunk).await {
                Ok(0) => break,
                Ok(read) => read,
                Err(e) => {
                    let _ = sink.updates.send(StreamUpdate::Broken(cause(&e))).await;
                    break;
                }
            };
            decoded_bytes += read;
            kept.add_raw(&chunk[..read]);
            let at_ms = now_millis();
            let events: Vec<ReceivedEvent> = parser
                .push(&chunk[..read])
                .into_iter()
                .map(|event| ReceivedEvent { at_ms, event })
                .collect();
            for received in &events {
                kept.add(received.event.clone());
            }
            if !events.is_empty() {
                let _ = sink.updates.send(StreamUpdate::Events(events)).await;
            }
        }
    };
    tokio::select! {
        biased;
        () = sink.stop.cancelled() => {}
        () = reading => {}
    }

    let truncated = kept.raw.is_none();
    Response {
        status: status.as_u16(),
        reason,
        headers,
        body: kept.into_body(),
        truncated,
        size: BodySize {
            wire: wire.load(Ordering::Relaxed),
            decoded: decoded_bytes,
        },
        redirects: Vec::new(),
        sent: None,
        attempts: 1,
        timings: None,
        grpc: None,
    }
}

fn cause(error: &io::Error) -> String {
    let mut cause: &dyn std::error::Error = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}

fn decoded(response: reqwest::Response, wire: Arc<AtomicUsize>) -> Pin<Box<dyn AsyncRead + Send>> {
    let encoding = Encoding::of(response.headers());
    let input = StreamReader::new(
        response
            .bytes_stream()
            .inspect_ok(move |chunk| {
                wire.fetch_add(chunk.len(), Ordering::Relaxed);
            })
            .map_err(io::Error::other),
    );
    match encoding {
        None => Box::pin(input),
        Some(encoding) => encoding.decoder(input),
    }
}

/// What stays of a stream: all of it up to `limit` bytes, then its newest
/// events.
struct Kept {
    raw: Option<Vec<u8>>,
    events: VecDeque<SseEvent>,
    size: usize,
    limit: usize,
}

impl Kept {
    fn new(limit: usize) -> Self {
        Self {
            raw: Some(Vec::new()),
            events: VecDeque::new(),
            size: 0,
            limit,
        }
    }

    fn add_raw(&mut self, bytes: &[u8]) {
        if let Some(raw) = &mut self.raw {
            if raw.len() + bytes.len() > self.limit {
                self.raw = None;
            } else {
                raw.extend_from_slice(bytes);
            }
        }
    }

    fn add(&mut self, event: SseEvent) {
        self.size += event.size();
        self.events.push_back(event);
        while self.events.len() > MAX_EVENTS || (self.size > self.limit && self.events.len() > 1) {
            let Some(oldest) = self.events.pop_front() else {
                break;
            };
            self.size -= oldest.size();
            self.raw = None;
        }
    }

    fn into_body(self) -> Vec<u8> {
        self.raw
            .unwrap_or_else(|| sse::to_text(&self.events).into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(data: &str) -> SseEvent {
        SseEvent {
            data: data.into(),
            ..SseEvent::default()
        }
    }

    #[test]
    fn a_long_stream_keeps_its_newest_events() {
        let mut kept = Kept::new(1_000_000);
        for n in 0..=MAX_EVENTS {
            kept.add_raw(b"x");
            kept.add(event(&n.to_string()));
        }
        let events = sse::parse(&String::from_utf8(kept.into_body()).unwrap());
        assert_eq!(events.len(), MAX_EVENTS);
        assert_eq!(events[0].data, "1");
    }

    #[test]
    fn a_big_stream_keeps_what_fits() {
        let mut kept = Kept::new(10);
        for data in ["aaaa", "bbbb", "cccc"] {
            kept.add_raw(data.as_bytes());
            kept.add(event(data));
        }
        assert_eq!(kept.into_body(), b"data: bbbb\n\ndata: cccc\n\n");
        let mut kept = Kept::new(10);
        kept.add_raw(b"data:a\n\n");
        kept.add(event("a"));
        assert_eq!(kept.into_body(), b"data:a\n\n", "as it was sent");
    }
}
