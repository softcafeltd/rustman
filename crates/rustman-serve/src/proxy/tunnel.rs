use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use hyper::body::Incoming;
use hyper::http::uri::Authority;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use rustman_core::capture::Capture;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

use super::recorder::Recording;
use super::{ProxyBody, Running, boxed, refusal};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

impl Running {
    /// Answers `CONNECT` and passes bytes both ways, unread unless the host is
    /// to be intercepted.
    pub(super) async fn tunnel(&self, request: Request<Incoming>) -> Response<ProxyBody> {
        let Some(target) = request
            .uri()
            .authority()
            .filter(|target| target.port_u16().is_some())
            .cloned()
        else {
            return refusal(StatusCode::BAD_REQUEST, "CONNECT needs a host and a port");
        };
        if self.is_own_address(request.uri()) {
            return refusal(StatusCode::BAD_REQUEST, "The proxy can't connect to itself");
        }
        let Ok(slot) = Arc::clone(&self.server.tunnels).try_acquire_owned() else {
            return refusal(StatusCode::SERVICE_UNAVAILABLE, "Too many open tunnels");
        };
        let is_recorded = self.server.records(target.host());
        if is_recorded && let Some(ca) = self.server.interceptor.authority_for(&target) {
            return self.intercept(request, target, ca, slot);
        }
        let recording = is_recorded.then(|| {
            self.record(Capture {
                method: request.method().to_string(),
                url: target.to_string(),
                tunnel: true,
                ..Capture::default()
            })
        });
        let upstream = match self.connect(&target).await {
            Ok(upstream) => upstream,
            Err(error) => {
                if let Some(mut recording) = recording {
                    recording.capture.error = Some(error.clone());
                }
                return refusal(StatusCode::BAD_GATEWAY, &error);
            }
        };
        let cancel = self.cancel.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let mut recording = recording;
            if let Some(recording) = &mut recording {
                recording.capture.status = Some(200);
                recording.capture.timings.wait_ms = recording.elapsed_ms();
            }
            tokio::select! {
                () = cancel.cancelled() => {}
                () = pass_bytes(request, upstream, &mut recording) => {}
            }
        });
        Response::new(boxed(""))
    }

    async fn connect(&self, target: &Authority) -> Result<TcpStream, String> {
        let host = target.host().trim_matches(['[', ']']);
        let port = target.port_u16().unwrap_or(443);
        let connecting = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)));
        tokio::select! {
            () = self.cancel.cancelled() => Err("The proxy was stopped".to_owned()),
            connected = connecting => match connected {
                Ok(Ok(stream)) => Ok(stream),
                Ok(Err(error)) => Err(format!("Connecting to {target} failed: {error}")),
                Err(_) => Err(format!(
                    "Connecting to {target} took longer than {} seconds",
                    CONNECT_TIMEOUT.as_secs()
                )),
            },
        }
    }
}

async fn pass_bytes(
    request: Request<Incoming>,
    upstream: TcpStream,
    recording: &mut Option<Recording>,
) {
    let upgraded = match hyper::upgrade::on(request).await {
        Ok(upgraded) => upgraded,
        Err(error) => {
            if let Some(recording) = recording {
                recording.capture.error = Some(format!("The client left: {error}"));
            }
            return;
        }
    };
    let (sent, received) = (Arc::<AtomicU64>::default(), Arc::<AtomicU64>::default());
    let _counts = CountsOnDrop {
        recording,
        sent: Arc::clone(&sent),
        received: Arc::clone(&received),
    };
    let mut client = Counted {
        stream: TokioIo::new(upgraded),
        read: sent,
        written: received,
    };
    let mut upstream = upstream;
    // Either side closing hard is how many tunnels end.
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
}

/// Records the bytes passed however the tunnel ends.
struct CountsOnDrop<'a> {
    recording: &'a mut Option<Recording>,
    sent: Arc<AtomicU64>,
    received: Arc<AtomicU64>,
}

impl Drop for CountsOnDrop<'_> {
    fn drop(&mut self) {
        if let Some(recording) = self.recording {
            recording.capture.response_body.size = self.received.load(Ordering::Relaxed);
            recording
                .request_body
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .size = self.sent.load(Ordering::Relaxed);
        }
    }
}

struct Counted<S> {
    stream: S,
    read: Arc<AtomicU64>,
    written: Arc<AtomicU64>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Counted<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        let polled = Pin::new(&mut self.stream).poll_read(context, buffer);
        let count = buffer.filled().len() - before;
        self.read.fetch_add(count as u64, Ordering::Relaxed);
        polled
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Counted<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let polled = Pin::new(&mut self.stream).poll_write(context, data);
        if let Poll::Ready(Ok(count)) = &polled {
            self.written.fetch_add(*count as u64, Ordering::Relaxed);
        }
        polled
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}
