use std::collections::HashMap;
use std::fmt::Debug;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use tower::{Layer, Service};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Setup {
    pub dns: Option<Duration>,
    pub connect: Duration,
}

#[derive(Default)]
struct Ledger {
    resolved: HashMap<String, Duration>,
    opened: HashMap<String, Vec<Setup>>,
}

static LEDGER: LazyLock<Mutex<Ledger>> = LazyLock::new(Mutex::default);

const KEPT_PER_HOST: usize = 64;

fn ledger() -> std::sync::MutexGuard<'static, Ledger> {
    LEDGER.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn claim(host: &str) -> Option<Setup> {
    let opened = ledger().opened.remove(&host.to_ascii_lowercase())?;
    Some(opened.into_iter().fold(Setup::default(), |sum, one| Setup {
        dns: match (sum.dns, one.dns) {
            (None, other) | (other, None) => other,
            (Some(a), Some(b)) => Some(a + b),
        },
        connect: sum.connect + one.connect,
    }))
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TimedResolver;

impl Resolve for TimedResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_ascii_lowercase();
        Box::pin(async move {
            let started = Instant::now();
            let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();
            ledger().resolved.insert(host, started.elapsed());
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TimedConnect;

impl<S> Layer<S> for TimedConnect {
    type Service = TimedConnectService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        TimedConnectService { inner }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TimedConnectService<S> {
    inner: S,
}

impl<S, Target> Service<Target> for TimedConnectService<S>
where
    S: Service<Target>,
    S::Future: Send + 'static,
    S::Response: 'static,
    S::Error: 'static,
    Target: Debug,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, target: Target) -> Self::Future {
        let host = host_of(&format!("{target:?}"));
        let started = Instant::now();
        let connecting = self.inner.call(target);
        Box::pin(async move {
            let connection = connecting.await?;
            if let Some(host) = host {
                let total = started.elapsed();
                let mut ledger = ledger();
                let dns = ledger.resolved.remove(&host).map(|d| d.min(total));
                let kept = ledger.opened.entry(host).or_default();
                if kept.len() < KEPT_PER_HOST {
                    kept.push(Setup {
                        dns,
                        connect: total - dns.unwrap_or_default(),
                    });
                }
            }
            Ok(connection)
        })
    }
}

fn host_of(debug: &str) -> Option<String> {
    let rest = debug.split_once("://")?.1;
    let authority = rest.split(['/', ')', '?']).next()?;
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']')?.0,
        None => authority
            .rsplit_once(':')
            .map_or(authority, |(host, port)| {
                if port.bytes().all(|b| b.is_ascii_digit()) {
                    host
                } else {
                    authority
                }
            }),
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::host_of;

    #[test]
    fn reads_the_host_from_the_debug_form() {
        assert_eq!(
            host_of("Unnameable(https://Example.com/)").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            host_of("Unnameable(http://127.0.0.1:8080/)").as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(
            host_of("Unnameable(http://[::1]:80/)").as_deref(),
            Some("::1")
        );
        assert_eq!(
            host_of("Unnameable(http://u:p@host:9/x)").as_deref(),
            Some("host")
        );
        assert_eq!(host_of("garbage"), None);
    }
}
