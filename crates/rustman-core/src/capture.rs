//! Traffic recorded by the capture proxy. Kept in memory only: captures
//! hold other programs' secrets.

mod paused;
mod request;
mod rules;
mod search;

use std::collections::VecDeque;
use std::sync::Arc;

use crate::leaks::is_allowed_host;

pub use paused::{PausedCall, PausedMessage, Verdict};
pub use rules::{
    CallMatch, HeaderEdit, LocalAnswer, MAX_DELAY_MS, MessageSide, ProxyRule, RuleAction, RulePlan,
    plan,
};
pub use search::{CaptureKind, CaptureSearch};

pub const MAX_CAPTURES: usize = 5_000;
pub const MAX_CAPTURED_BYTES: usize = 200 * 1024 * 1024;
pub const MAX_REQUEST_BODY: usize = 1024 * 1024;
pub const MAX_RESPONSE_BODY: usize = 5 * 1024 * 1024;

/// The start of a body as it was sent, still encoded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapturedBody {
    pub bytes: Vec<u8>,
    /// Bytes that went through, kept or not.
    pub size: u64,
}

impl CapturedBody {
    /// Counts `data` and keeps what fits in `limit`.
    pub fn add(&mut self, data: &[u8], limit: usize) {
        self.size += data.len() as u64;
        let room = limit.saturating_sub(self.bytes.len());
        self.bytes.extend_from_slice(&data[..data.len().min(room)]);
    }

    pub fn is_cut(&self) -> bool {
        self.size > self.bytes.len() as u64
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureTimings {
    /// Until the response's status and headers arrived.
    pub wait_ms: u64,
    pub total_ms: u64,
}

/// One exchange, or one tunnel, of which only the ends and sizes are known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capture {
    pub id: u64,
    /// Milliseconds since the Unix epoch.
    pub started_at: i64,
    pub method: String,
    /// For a tunnel, `host:port`.
    pub url: String,
    pub request_headers: Vec<(String, String)>,
    pub request_body: CapturedBody,
    /// `None` until a response arrives.
    pub status: Option<u16>,
    pub response_headers: Vec<(String, String)>,
    pub response_body: CapturedBody,
    pub timings: CaptureTimings,
    pub tunnel: bool,
    pub finished: bool,
    /// Why no complete response came back.
    pub error: Option<String>,
    /// What the proxy's rules did to the call.
    pub note: Option<String>,
}

impl Capture {
    /// The host called, with its port when the URL has one.
    pub fn host(&self) -> &str {
        let rest = self
            .url
            .split_once("://")
            .map_or(&*self.url, |(_, rest)| rest);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host)
    }

    /// The path and query called; empty for a tunnel.
    pub fn target(&self) -> &str {
        if self.tunnel {
            return "";
        }
        let rest = self
            .url
            .split_once("://")
            .map_or(&*self.url, |(_, rest)| rest);
        rest.find(['/', '?']).map_or("/", |start| &rest[start..])
    }

    pub fn has_failed(&self) -> bool {
        self.error.is_some() || self.status.is_some_and(|status| status >= 400)
    }

    fn weight(&self) -> usize {
        let text = |headers: &[(String, String)]| {
            headers
                .iter()
                .map(|(name, value)| name.len() + value.len())
                .sum::<usize>()
        };
        size_of::<Self>()
            + self.url.len()
            + text(&self.request_headers)
            + text(&self.response_headers)
            + self.request_body.bytes.len()
            + self.response_body.bytes.len()
    }
}

/// The latest captures, oldest dropped first.
#[derive(Debug)]
pub struct CaptureBuffer {
    items: VecDeque<Arc<Capture>>,
    bytes: usize,
    max_items: usize,
    max_bytes: usize,
}

impl Default for CaptureBuffer {
    fn default() -> Self {
        Self::with_limits(MAX_CAPTURES, MAX_CAPTURED_BYTES)
    }
}

impl CaptureBuffer {
    pub fn with_limits(max_items: usize, max_bytes: usize) -> Self {
        Self {
            items: VecDeque::new(),
            bytes: 0,
            max_items,
            max_bytes,
        }
    }

    /// Adds `capture`, or replaces the one with its id. A finished capture
    /// whose first half was dropped already stays dropped.
    pub fn put(&mut self, capture: Capture) {
        let weight = capture.weight();
        match self.position(capture.id) {
            Some(index) => {
                self.bytes = self.bytes - self.items[index].weight() + weight;
                self.items[index] = Arc::new(capture);
            }
            None if self
                .items
                .front()
                .is_some_and(|oldest| capture.id < oldest.id) => {}
            None => {
                let after = self.items.partition_point(|known| known.id < capture.id);
                self.bytes += weight;
                self.items.insert(after, Arc::new(capture));
            }
        }
        while self.items.len() > self.max_items
            || (self.bytes > self.max_bytes && self.items.len() > 1)
        {
            if let Some(dropped) = self.items.pop_front() {
                self.bytes -= dropped.weight();
            }
        }
    }

    fn position(&self, id: u64) -> Option<usize> {
        self.items.binary_search_by_key(&id, |known| known.id).ok()
    }

    pub fn get(&self, id: u64) -> Option<&Arc<Capture>> {
        self.position(id).map(|index| &self.items[index])
    }

    /// Oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Arc<Capture>> + ExactSizeIterator {
        self.items.iter()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.bytes = 0;
    }
}

/// Which hosts are recorded; the rest are only passed on. Lists are written
/// like an environment's allowed hosts: names split by commas or spaces,
/// `*.` for every subdomain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostFilter {
    /// Empty records every host.
    pub only: String,
    pub never: String,
}

impl HostFilter {
    pub fn records(&self, host: &str) -> bool {
        let includes = is_empty_list(&self.only) || is_listed_host(&self.only, host);
        includes && !is_listed_host(&self.never, host)
    }
}

fn is_empty_list(list: &str) -> bool {
    list.split([',', ' ', '\n', '\t', ';']).all(str::is_empty)
}

/// Whether `list` names `host`, which may have a port. An empty list names
/// none.
pub fn is_listed_host(list: &str, host: &str) -> bool {
    !is_empty_list(list) && is_allowed_host(list, &host.to_ascii_lowercase())
}

/// The certificate authority HTTPS interception signs with.
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyCa {
    pub name: String,
    pub cert_pem: String,
    pub key_pem: String,
    /// Milliseconds since the Unix epoch.
    pub created_at: i64,
}

impl std::fmt::Debug for ProxyCa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxyCa")
            .field("name", &self.name)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(id: u64, body: usize) -> Capture {
        let mut capture = Capture {
            id,
            ..Capture::default()
        };
        capture.response_body.add(&vec![0; body], MAX_RESPONSE_BODY);
        capture
    }

    fn ids(buffer: &CaptureBuffer) -> Vec<u64> {
        buffer.iter().map(|capture| capture.id).collect()
    }

    #[test]
    fn a_capture_names_its_host_and_target() {
        let parts = |url: &str, tunnel| {
            let capture = Capture {
                url: url.into(),
                tunnel,
                ..Capture::default()
            };
            (capture.host().to_owned(), capture.target().to_owned())
        };
        let both = |host: &str, target: &str| (host.to_owned(), target.to_owned());
        assert_eq!(
            parts("http://a.test:81/x/y?q=1", false),
            both("a.test:81", "/x/y?q=1")
        );
        assert_eq!(parts("https://u:p@a.test?q", false), both("a.test", "?q"));
        assert_eq!(parts("http://a.test", false), both("a.test", "/"));
        assert_eq!(parts("a.test:443", true), both("a.test:443", ""));
        assert_eq!(parts("", false), both("", "/"));
    }

    #[test]
    fn a_body_keeps_its_start_and_its_full_size() {
        let mut body = CapturedBody::default();
        body.add(b"abc", 5);
        assert!(!body.is_cut());
        body.add(b"defg", 5);
        assert_eq!((body.bytes.as_slice(), body.size), (&b"abcde"[..], 7));
        assert!(body.is_cut());
    }

    #[test]
    fn the_oldest_captures_go_first_by_count_and_by_size() {
        let mut buffer = CaptureBuffer::with_limits(3, 10_000);
        for id in 1..=5 {
            buffer.put(capture(id, 10));
        }
        assert_eq!(ids(&buffer), [3, 4, 5]);
        buffer.put(capture(4, 9_000));
        assert_eq!(ids(&buffer), [3, 4, 5], "one id is one entry");
        buffer.put(capture(6, 5_000));
        assert_eq!(ids(&buffer), [5, 6]);
        buffer.put(capture(1, 10));
        assert_eq!(ids(&buffer), [5, 6], "a dropped capture stays dropped");
        buffer.put(capture(7, 50_000));
        assert_eq!(ids(&buffer), [7], "the latest is kept whatever its size");
        buffer.clear();
        buffer.put(capture(8, 0));
        assert_eq!(buffer.len(), 1);
    }

    #[test]
    fn a_capture_that_reports_late_takes_its_place() {
        let mut buffer = CaptureBuffer::default();
        for id in [1, 3, 2] {
            buffer.put(capture(id, 0));
        }
        assert_eq!(ids(&buffer), [1, 2, 3]);
        assert_eq!(buffer.get(2).unwrap().id, 2);
    }

    #[test]
    fn hosts_are_recorded_by_the_two_lists() {
        let filter = |only: &str, never: &str| HostFilter {
            only: only.into(),
            never: never.into(),
        };
        assert!(filter("", "").records("api.test"));
        assert!(filter("*.api.test", "").records("eu.api.test"));
        assert!(!filter("*.api.test", "").records("other.test"));
        assert!(!filter("", "other.test").records("other.test"));
        assert!(!filter("*.api.test", "eu.api.test").records("EU.api.test"));
        assert!(filter(" , ", ", ").records("api.test"));
    }
}
