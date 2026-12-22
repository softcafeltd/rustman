//! A forward proxy that records what goes through it.

mod ca;
mod exchange;
mod hold;
mod intercept;
mod local;
mod recorder;
mod resumed;
mod tunnel;

use std::collections::HashMap;
use std::error::Error;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Method, Request, Response, StatusCode, Uri};
use rustman_core::capture::{Capture, HostFilter, PausedCall, ProxyRule, Verdict};
use rustman_core::mock::MockEngine;
use tokio::sync::Semaphore;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

use crate::listener::{Listener, bind_failure};
use hold::Held;
use intercept::Interceptor;
use recorder::Recording;

pub use ca::{CertificateAuthority, fingerprint, generate_ca};
pub use hold::HELD_FOR;
pub use intercept::Interception;

const MAX_TUNNELS: u32 = 1_000;
const TUNNELS_CLOSE_WITHIN: Duration = Duration::from_secs(2);

type BoxError = Box<dyn Error + Send + Sync>;
type ProxyBody = UnsyncBoxBody<Bytes, BoxError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyEvent {
    Started {
        port: u16,
    },
    /// Sent when an exchange starts and again when it ends, with one id.
    Captured(Box<Capture>),
    /// A client didn't accept the certificate made for `host`, so the host
    /// is passed through undecrypted from now on.
    InterceptionRefused {
        host: String,
        reason: String,
    },
    /// A call waits for [`ProxyServer::resume`].
    Paused(Box<PausedCall>),
    /// The paused call with this id no longer waits.
    Resumed(u64),
    Stopped,
    Failed(String),
}

/// What the proxy changes in the calls it passes on.
#[derive(Debug, Clone, Default)]
pub struct Rewrites {
    pub rules: Vec<ProxyRule>,
    /// By collection id, for the rules that answer like a mock.
    pub mocks: HashMap<String, Arc<MockEngine>>,
}

/// A proxy whose filter and rules can change while it runs.
#[derive(Debug, Clone)]
pub struct ProxyServer {
    client: reqwest::Client,
    filter: Arc<RwLock<Arc<HostFilter>>>,
    last_id: Arc<AtomicU64>,
    tunnels: Arc<Semaphore>,
    interceptor: Arc<Interceptor>,
    rewrites: Arc<RwLock<Arc<Rewrites>>>,
    held: Arc<Held>,
}

/// What the handler of one running proxy works with.
#[derive(Debug, Clone)]
struct Running {
    server: ProxyServer,
    port: u16,
    events: UnboundedSender<ProxyEvent>,
    cancel: CancellationToken,
}

impl ProxyServer {
    /// Forwards through `client`, which must follow no redirects, keep no
    /// cookies, decode no bodies, and not use this proxy itself
    /// (`rustman_http::try_build_forwarding_client`).
    pub fn new(client: reqwest::Client, filter: HostFilter) -> Self {
        Self {
            client,
            filter: Arc::new(RwLock::new(Arc::new(filter))),
            last_id: Arc::default(),
            tunnels: Arc::new(Semaphore::new(MAX_TUNNELS as usize)),
            interceptor: Arc::default(),
            rewrites: Arc::default(),
            held: Arc::default(),
        }
    }

    /// Numbers captures after `id`, so a proxy started again adds to the
    /// ones already kept.
    pub fn continuing_after(self, id: u64) -> Self {
        self.last_id.store(id, Ordering::Relaxed);
        self
    }

    pub fn set_filter(&self, filter: HostFilter) {
        *self.filter.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(filter);
    }

    /// Decrypts the hosts `interception` names, or none. Hosts whose clients
    /// refused before are tried again.
    pub fn set_interception(&self, interception: Option<Interception>) {
        self.interceptor.set(interception);
    }

    /// Changes calls from now on as `rewrites` says.
    pub fn set_rewrites(&self, rewrites: Rewrites) {
        *self
            .rewrites
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::new(rewrites);
    }

    fn rewrites(&self) -> Arc<Rewrites> {
        Arc::clone(&self.rewrites.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Lets the paused call `id` go on, or ends it.
    pub fn resume(&self, id: u64, verdict: Verdict) {
        self.held.decide(id, verdict);
    }

    fn records(&self, host: &str) -> bool {
        let filter = Arc::clone(&self.filter.read().unwrap_or_else(PoisonError::into_inner));
        filter.records(host)
    }

    /// Serves on `port` (0 takes a free one) until `cancel`.
    pub async fn run(
        self,
        port: u16,
        events: UnboundedSender<ProxyEvent>,
        cancel: CancellationToken,
    ) {
        let listener = match Listener::bind(port).await {
            Ok(listener) => listener,
            Err(error) => {
                let _ = events.send(ProxyEvent::Failed(bind_failure(port, &error)));
                return;
            }
        };
        let port = listener.port();
        let _ = events.send(ProxyEvent::Started { port });
        let tunnels = Arc::clone(&self.tunnels);
        let running = Running {
            server: self,
            port,
            events: events.clone(),
            cancel: cancel.clone(),
        };
        let handler = move |request| {
            let running = running.clone();
            async move { running.answer(request).await }
        };
        listener.serve(handler, cancel).await;
        let all_closed = tunnels.acquire_many(MAX_TUNNELS);
        let _ = tokio::time::timeout(TUNNELS_CLOSE_WITHIN, all_closed).await;
        let _ = events.send(ProxyEvent::Stopped);
    }
}

impl Running {
    async fn answer(&self, request: Request<Incoming>) -> Response<ProxyBody> {
        if request.method() == Method::CONNECT {
            return self.tunnel(request).await;
        }
        let uri = request.uri();
        if uri.scheme_str() != Some("http") || uri.host().is_none() || self.is_own_address(uri) {
            return refusal(
                StatusCode::BAD_REQUEST,
                "This is Rustman's capture proxy. Set it as the HTTP proxy of a program to record its traffic.",
            );
        }
        self.forward(request).await
    }

    /// Whether `uri` leads back to this proxy.
    fn is_own_address(&self, uri: &Uri) -> bool {
        let host = uri.host().unwrap_or_default();
        let is_local = host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback() || ip == IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        is_local && uri.port_u16().unwrap_or(80) == self.port
    }

    /// Reports that `exchange` started and records the rest of it.
    fn record(&self, exchange: Capture) -> Recording {
        let capture = Capture {
            id: self.server.last_id.fetch_add(1, Ordering::Relaxed) + 1,
            started_at: rustman_core::time::now_millis(),
            ..exchange
        };
        let _ = self
            .events
            .send(ProxyEvent::Captured(Box::new(capture.clone())));
        Recording {
            running: self.clone(),
            capture,
            request_body: Arc::default(),
            started: Instant::now(),
        }
    }
}

fn boxed(text: impl Into<Bytes>) -> ProxyBody {
    Full::new(text.into())
        .map_err(|never| match never {})
        .boxed_unsync()
}

fn refusal(status: StatusCode, reason: &str) -> Response<ProxyBody> {
    let mut response = Response::new(boxed(format!("{reason}\n")));
    *response.status_mut() = status;
    response.headers_mut().insert(
        hyper::header::CONTENT_TYPE,
        hyper::header::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}
