use std::collections::BTreeSet;
use std::convert::Infallible;
use std::io::ErrorKind;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use hyper::body::Incoming;
use hyper::http::uri::{Authority, PathAndQuery, Scheme};
use hyper::service::service_fn;
use hyper::{Request, Response, Uri};
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto;
use rustman_core::capture::{Capture, is_listed_host};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::OwnedSemaphorePermit;
use tokio_rustls::LazyConfigAcceptor;
use tokio_rustls::server::TlsStream;

use super::ca::CertificateAuthority;
use super::{ProxyBody, ProxyEvent, Running, boxed};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

/// Which HTTPS hosts are decrypted, and with whose certificates.
#[derive(Debug, Clone)]
pub struct Interception {
    pub ca: Arc<CertificateAuthority>,
    /// Written like an environment's allowed hosts. Empty decrypts none.
    pub hosts: String,
}

/// The interception in effect and the hosts whose clients refused it.
#[derive(Debug, Default)]
pub(super) struct Interceptor {
    current: RwLock<Option<Interception>>,
    refused: Mutex<BTreeSet<String>>,
}

impl Interceptor {
    pub(super) fn set(&self, interception: Option<Interception>) {
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = interception;
        self.refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Who signs for `target`, unless its traffic is to be left alone.
    pub(super) fn authority_for(&self, target: &Authority) -> Option<Arc<CertificateAuthority>> {
        let current = self.current.read().unwrap_or_else(PoisonError::into_inner);
        let interception = current.as_ref()?;
        let is_refused = self
            .refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(target.as_str());
        (is_listed_host(&interception.hosts, target.as_str()) && !is_refused)
            .then(|| Arc::clone(&interception.ca))
    }

    fn refuse(&self, target: &Authority) {
        self.refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(target.to_string());
    }
}

enum Handshake<S> {
    Done(Box<TlsStream<S>>),
    /// The client left before it said anything, as browsers do with
    /// connections they opened just in case.
    Unused,
    Refused(String),
}

impl Running {
    /// Answers `CONNECT` as if it were the server, and records what is asked
    /// inside. A client that refuses the certificate is passed through
    /// untouched from its next connection on.
    pub(super) fn intercept(
        &self,
        request: Request<Incoming>,
        target: Authority,
        ca: Arc<CertificateAuthority>,
        slot: OwnedSemaphorePermit,
    ) -> Response<ProxyBody> {
        let running = self.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let cancel = running.cancel.clone();
            tokio::select! {
                () = cancel.cancelled() => {}
                () = running.serve_inside(request, &target, &ca) => {}
            }
        });
        Response::new(boxed(""))
    }

    async fn serve_inside(
        &self,
        request: Request<Incoming>,
        target: &Authority,
        ca: &CertificateAuthority,
    ) {
        let method = request.method().to_string();
        let Ok(upgraded) = hyper::upgrade::on(request).await else {
            return;
        };
        let handshake = shake_hands(TokioIo::new(upgraded), target.host(), ca);
        let stream = match tokio::time::timeout(HANDSHAKE_TIMEOUT, handshake).await {
            Ok(Handshake::Done(stream)) => stream,
            Ok(Handshake::Refused(reason)) => {
                self.server.interceptor.refuse(target);
                let _ = self.events.send(ProxyEvent::InterceptionRefused {
                    host: target.to_string(),
                    reason: reason.clone(),
                });
                let mut recording = self.record(Capture {
                    method,
                    url: target.to_string(),
                    tunnel: true,
                    ..Capture::default()
                });
                recording.capture.error = Some(format!(
                    "The client didn't accept Rustman's certificate ({reason}). Its next connections to this host pass through undecrypted."
                ));
                return;
            }
            Ok(Handshake::Unused) | Err(_) => return,
        };
        let (running, target) = (self.clone(), target.clone());
        let service = service_fn(move |request: Request<Incoming>| {
            let running = running.clone();
            let request = addressed_to(&target, request);
            async move { Ok::<_, Infallible>(running.forward(request).await) }
        });
        // A client that hangs up or sends nonsense ends only itself.
        let _ = auto::Builder::new(TokioExecutor::new())
            .serve_connection(TokioIo::new(stream), service)
            .await;
    }
}

async fn shake_hands<S>(stream: S, host: &str, ca: &CertificateAuthority) -> Handshake<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let hello = match LazyConfigAcceptor::new(rustls::server::Acceptor::default(), stream).await {
        Ok(hello) => hello,
        Err(error) if error.kind() == ErrorKind::InvalidData => {
            return Handshake::Refused(format!("it did not start TLS: {error}"));
        }
        Err(_) => return Handshake::Unused,
    };
    let name = hello
        .client_hello()
        .server_name()
        .unwrap_or(host)
        .to_owned();
    let config = match ca.server_config(&name, rustman_core::time::now_millis()) {
        Ok(config) => config,
        Err(error) => return Handshake::Refused(error),
    };
    match hello.into_stream(config).await {
        Ok(stream) => Handshake::Done(Box::new(stream)),
        Err(error) => Handshake::Refused(error.to_string()),
    }
}

/// `request`, which names only a path, as one for the tunnel's target.
fn addressed_to(target: &Authority, mut request: Request<Incoming>) -> Request<Incoming> {
    let authority = match target.port_u16() {
        Some(443) => target
            .as_str()
            .strip_suffix(":443")
            .and_then(|host| host.parse().ok())
            .unwrap_or_else(|| target.clone()),
        _ => target.clone(),
    };
    let path = request
        .uri()
        .path_and_query()
        .cloned()
        .unwrap_or_else(|| PathAndQuery::from_static("/"));
    let mut parts = hyper::http::uri::Parts::default();
    parts.scheme = Some(Scheme::HTTPS);
    parts.authority = Some(authority);
    parts.path_and_query = Some(path);
    if let Ok(uri) = Uri::from_parts(parts) {
        *request.uri_mut() = uri;
    }
    request
}
