use std::error::Error;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Instant;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Body;
use hyper::header::{HeaderName, HeaderValue};
use hyper::http::request::Parts;
use hyper::{Request, Response, StatusCode};
use rustman_core::mock::{Incoming, MockEngine, MockResponse};
use rustman_core::url::parse_query;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::listener::{Listener, bind_failure};

/// The largest request body read; a longer one is answered with 413.
pub const MAX_BODY: usize = 10 * 1024 * 1024;

/// What a running server reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServeEvent {
    Started {
        port: u16,
    },
    Hit {
        method: String,
        /// With its query.
        path: String,
        /// The request the call matched and the example that answered.
        matched: Option<(String, Option<String>)>,
        status: u16,
        ms: u64,
    },
    Stopped,
    Failed(String),
}

/// A mock whose collection can change while it runs.
#[derive(Debug, Clone, Default)]
pub struct MockServer {
    engine: Arc<RwLock<Arc<MockEngine>>>,
}

impl MockServer {
    pub fn new(engine: MockEngine) -> Self {
        Self {
            engine: Arc::new(RwLock::new(Arc::new(engine))),
        }
    }

    /// Answers calls from now on with `engine`.
    pub fn replace(&self, engine: MockEngine) {
        *self.engine.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(engine);
    }

    fn engine(&self) -> Arc<MockEngine> {
        Arc::clone(&self.engine.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Serves on `port` (0 takes a free one) until `cancel`. Hits are
    /// dropped rather than waited for when `events` is full.
    pub async fn run(self, port: u16, events: mpsc::Sender<ServeEvent>, cancel: CancellationToken) {
        let listener = match Listener::bind(port).await {
            Ok(listener) => listener,
            Err(error) => {
                let _ = events
                    .send(ServeEvent::Failed(bind_failure(port, &error)))
                    .await;
                return;
            }
        };
        let port = listener.port();
        let _ = events.send(ServeEvent::Started { port }).await;
        let hits = events.clone();
        let handler = move |request| {
            let (engine, hits) = (self.engine(), hits.clone());
            async move { answer(&engine, request, &hits).await }
        };
        listener.serve(handler, cancel).await;
        let _ = events.send(ServeEvent::Stopped).await;
    }
}

async fn answer(
    engine: &MockEngine,
    request: Request<hyper::body::Incoming>,
    hits: &mpsc::Sender<ServeEvent>,
) -> Response<Full<Bytes>> {
    let started = Instant::now();
    let (head, body) = request.into_parts();
    let method = head.method.as_str().to_owned();
    let path = head
        .uri
        .path_and_query()
        .map_or_else(|| head.uri.path().to_owned(), ToString::to_string);
    let (response, matched) = match read_body(body).await {
        Ok(body) => reply(engine, &head, body.into()).await,
        Err(status) => {
            let mut response = Response::new(Full::default());
            *response.status_mut() = status;
            (response, None)
        }
    };
    let _ = hits.try_send(ServeEvent::Hit {
        method,
        path,
        matched,
        status: response.status().as_u16(),
        ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    });
    response
}

/// The answer of `engine` to a call, after the delay it asks for, and the
/// request and example that gave it.
pub(crate) async fn reply(
    engine: &MockEngine,
    head: &Parts,
    body: Vec<u8>,
) -> (Response<Full<Bytes>>, Option<(String, Option<String>)>) {
    let call = Incoming {
        method: head.method.to_string(),
        path: head.uri.path().to_owned(),
        query: parse_query(head.uri.query().unwrap_or_default()),
        headers: head
            .headers
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect(),
        body,
    };
    let (random, _) = uuid::Uuid::new_v4().as_u64_pair();
    let outcome = engine.answer(&call, random);
    if !outcome.delay.is_zero() {
        tokio::time::sleep(outcome.delay).await;
    }
    (into_response(outcome.response), outcome.matched)
}

/// The whole body, or the status that refuses it. One announced as too long
/// is refused before it is sent.
pub(crate) async fn read_body<B>(body: B) -> Result<Bytes, StatusCode>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn Error + Send + Sync>>,
{
    if body.size_hint().lower() > MAX_BODY as u64 {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    match Limited::new(body, MAX_BODY).collect().await {
        Ok(body) => Ok(body.to_bytes()),
        Err(error) if error.is::<http_body_util::LengthLimitError>() => {
            Err(StatusCode::PAYLOAD_TOO_LARGE)
        }
        Err(_) => Err(StatusCode::BAD_REQUEST),
    }
}

/// Saved headers a response can't carry are left out.
fn into_response(answer: MockResponse) -> Response<Full<Bytes>> {
    let status = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::OK);
    let has_body = !matches!(status.as_u16(), 204 | 205 | 304);
    let body = if has_body { answer.body } else { String::new() };
    let mut response = Response::new(Full::new(Bytes::from(body)));
    *response.status_mut() = status;
    for (name, value) in &answer.headers {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_bytes(value.as_bytes()),
        ) {
            response.headers_mut().append(name, value);
        }
    }
    response
}
