use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rustman_core::capture::{PausedCall, PausedMessage, Verdict};
use tokio::sync::oneshot;

use super::{ProxyEvent, Running};

/// How long a call waits at a breakpoint before it goes on unchanged.
pub const HELD_FOR: Duration = Duration::from_secs(60);

type Waiting = HashMap<u64, oneshot::Sender<Verdict>>;

/// The calls that wait at a breakpoint.
#[derive(Debug, Default)]
pub(super) struct Held {
    last_id: AtomicU64,
    waiting: Mutex<Waiting>,
}

impl Held {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn decide(&self, id: u64, verdict: Verdict) {
        if let Some(waiting) = self.waiting().remove(&id) {
            let _ = waiting.send(verdict);
        }
    }
}

/// Reports that a call no longer waits, also when its client hung up.
struct Pause<'a> {
    running: &'a Running,
    id: u64,
}

impl Drop for Pause<'_> {
    fn drop(&mut self) {
        self.running.server.held.waiting().remove(&self.id);
        let _ = self.running.events.send(ProxyEvent::Resumed(self.id));
    }
}

impl Running {
    /// Shows `message` to the user and waits for what they decide.
    pub(super) async fn hold(&self, message: PausedMessage) -> Verdict {
        let held = &self.server.held;
        let id = held.last_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, decided) = oneshot::channel();
        held.waiting().insert(id, sender);
        let _pause = Pause { running: self, id };
        let held_ms = i64::try_from(HELD_FOR.as_millis()).unwrap_or(i64::MAX);
        let _ = self.events.send(ProxyEvent::Paused(Box::new(PausedCall {
            id,
            message,
            until: rustman_core::time::now_millis().saturating_add(held_ms),
        })));
        tokio::select! {
            () = self.cancel.cancelled() => Verdict::Abort,
            decided = tokio::time::timeout(HELD_FOR, decided) => match decided {
                Ok(Ok(verdict)) => verdict,
                Ok(Err(_)) | Err(_) => Verdict::Continue,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use rustman_core::capture::HostFilter;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;

    use super::*;
    use crate::proxy::ProxyServer;

    fn running() -> (Running, UnboundedReceiver<ProxyEvent>) {
        let (events, received) = unbounded_channel();
        let running = Running {
            server: ProxyServer::new(reqwest::Client::new(), HostFilter::default()),
            port: 0,
            events,
            cancel: CancellationToken::new(),
        };
        (running, received)
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_left_alone_goes_on_unchanged_after_a_minute() {
        let (running, mut events) = running();
        let started = Instant::now();
        let verdict = running.hold(PausedMessage::default()).await;
        assert_eq!(verdict, Verdict::Continue);
        assert_eq!(started.elapsed().as_secs(), 60);
        assert!(matches!(events.recv().await, Some(ProxyEvent::Paused(_))));
        assert_eq!(events.recv().await, Some(ProxyEvent::Resumed(1)));
        assert!(running.server.held.waiting().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_that_hangs_up_and_a_stopped_proxy_end_the_wait() {
        let (running, mut events) = running();
        let hung_up = tokio::time::timeout(
            Duration::from_secs(1),
            running.hold(PausedMessage::default()),
        );
        assert!(hung_up.await.is_err());
        assert!(matches!(events.recv().await, Some(ProxyEvent::Paused(_))));
        assert_eq!(events.recv().await, Some(ProxyEvent::Resumed(1)));
        running.cancel.cancel();
        let verdict = running.hold(PausedMessage::default()).await;
        assert_eq!(verdict, Verdict::Abort);
    }
}
