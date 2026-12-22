//! The capture proxy as the app shows it.

pub mod rules;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rustman_core::capture::{
    Capture, CaptureBuffer, CaptureSearch, CapturedBody, HostFilter, ProxyCa, ProxyRule,
};
use rustman_core::domain::response::SentHeader;
use rustman_core::secrets::is_credential_header;
use rustman_core::text::{human_size, pretty_json};
use rustman_serve::{CertificateAuthority, Interception, ProxyServer};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use rules::{PausedForm, RuleForm};

const DEFAULT_PORT: &str = "8899";
const BODY_SHOWN: usize = 32 * 1024;
const INDENTED_AT_MOST: usize = 1024 * 1024;

/// The certificate authority without its private key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaInfo {
    pub name: String,
    pub fingerprint: String,
    pub cert_pem: String,
    pub created_at: i64,
}

impl CaInfo {
    pub fn of(ca: &ProxyCa) -> Result<Self, String> {
        Ok(Self {
            name: ca.name.clone(),
            fingerprint: rustman_serve::fingerprint(&ca.cert_pem)?,
            cert_pem: ca.cert_pem.clone(),
            created_at: ca.created_at,
        })
    }
}

/// What the proxy records and decrypts, as typed. Host lists are written
/// like an environment's allowed hosts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    /// Empty takes any free port.
    pub port: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub only: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub never: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub decrypt: String,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT.to_owned(),
            only: String::new(),
            never: String::new(),
            decrypt: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureField {
    Port,
    Only,
    Never,
    Decrypt,
}

impl CaptureSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn port_number(&self) -> Result<u16, String> {
        if self.port.is_empty() {
            return Ok(0);
        }
        self.port
            .parse()
            .map_err(|_| format!("{} is not a port: use 1 to 65535", self.port))
    }

    pub fn filter(&self) -> HostFilter {
        HostFilter {
            only: self.only.clone(),
            never: self.never.clone(),
        }
    }

    pub fn decrypts(&self) -> bool {
        !self.decrypt.trim().is_empty()
    }

    pub fn field_mut(&mut self, field: CaptureField) -> &mut String {
        match field {
            CaptureField::Port => &mut self.port,
            CaptureField::Only => &mut self.only,
            CaptureField::Never => &mut self.never,
            CaptureField::Decrypt => &mut self.decrypt,
        }
    }
}

/// A proxy that was started and has not reported its end.
#[derive(Debug)]
pub struct RunningProxy {
    pub generation: u64,
    pub server: ProxyServer,
    pub cancel: CancellationToken,
    /// `None` until it listens.
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Side {
    Request,
    #[default]
    Response,
}

/// Headers and body of one side of a capture, ready to show.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadableMessage {
    pub headers: Vec<SentHeader>,
    /// The start of the body, when it is text.
    pub body: String,
    /// What `body` leaves out.
    pub note: Option<String>,
}

/// The capture whose detail is shown, with its bodies decoded.
#[derive(Debug, Clone)]
pub struct ReadableCapture {
    pub capture: Arc<Capture>,
    pub request: ReadableMessage,
    pub response: ReadableMessage,
}

impl ReadableCapture {
    /// `capture` must have its bodies decoded.
    pub fn of(capture: Capture) -> Self {
        Self {
            request: ReadableMessage::of(
                &capture.request_headers,
                &capture.request_body,
                capture.request_type(),
            ),
            response: ReadableMessage::of(
                &capture.response_headers,
                &capture.response_body,
                capture.response_type(),
            ),
            capture: Arc::new(capture),
        }
    }
}

impl ReadableMessage {
    fn of(headers: &[(String, String)], body: &CapturedBody, content_type: &str) -> Self {
        let headers = headers
            .iter()
            .map(|(name, value)| SentHeader {
                name: name.clone(),
                value: value.clone(),
                secret: is_credential_header(name) || name.eq_ignore_ascii_case("set-cookie"),
            })
            .collect();
        let (body, note) = shown_body(body, content_type);
        Self {
            headers,
            body,
            note,
        }
    }
}

/// The start of a text body, JSON indented, and what isn't shown of it.
fn shown_body(body: &CapturedBody, content_type: &str) -> (String, Option<String>) {
    let size = human_size(usize::try_from(body.size).unwrap_or(usize::MAX));
    let whole = match std::str::from_utf8(&body.bytes) {
        Ok(text) => text,
        Err(e) if body.is_cut() && e.error_len().is_none() => {
            std::str::from_utf8(&body.bytes[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => {
            let kind = if content_type.is_empty() {
                "of an unnamed type"
            } else {
                content_type
            };
            return (String::new(), Some(format!("{size} {kind}, not text")));
        }
    };
    let is_json = content_type.to_ascii_lowercase().contains("json");
    let indented = (is_json && whole.len() <= INDENTED_AT_MOST)
        .then(|| pretty_json(whole, false))
        .flatten();
    let mut text = indented.unwrap_or_else(|| whole.to_owned());
    let is_long = text.len() > BODY_SHOWN;
    text.truncate(text.floor_char_boundary(BODY_SHOWN));
    let note = match (is_long, body.is_cut()) {
        (true, _) => Some(format!(
            "The start of {size}. Open it in a tab to see more."
        )),
        (false, true) => Some(format!("The start of {size}. The rest wasn't recorded.")),
        (false, false) => None,
    };
    (text, note)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureMenu {
    ProxySettings,
    /// The saved requests an answer can become an example of.
    Examples(Vec<ExampleTarget>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Posix,
    PowerShell,
    Cmd,
}

impl Shell {
    pub const ALL: [Self; 3] = [Self::Posix, Self::PowerShell, Self::Cmd];

    pub fn label(self) -> &'static str {
        match self {
            Self::Posix => "Bash or zsh",
            Self::PowerShell => "PowerShell",
            Self::Cmd => "Command Prompt",
        }
    }

    /// The lines that point programs started from this shell at the proxy.
    /// curl reads `http_proxy` in lower case only.
    pub fn proxy_lines(self, port: u16) -> String {
        let url = format!("http://127.0.0.1:{port}");
        let set = |name: &str| match self {
            Self::Posix => format!("export {name}={url}\n"),
            Self::PowerShell => format!("$env:{name} = \"{url}\"\n"),
            Self::Cmd => format!("set {name}={url}\n"),
        };
        let names: &[&str] = match self {
            Self::Posix => &["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"],
            Self::PowerShell | Self::Cmd => &["HTTP_PROXY", "HTTPS_PROXY"],
        };
        names.iter().copied().map(set).collect()
    }
}

/// What an opened capture is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureUse {
    Tab,
    /// Send it again.
    Replay,
    Collection,
    Example(ExampleTarget),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExampleTarget {
    pub collection_id: String,
    pub request_id: String,
    pub label: String,
}

#[derive(Debug, Default)]
pub struct CapturePanel {
    pub ca: Option<CaInfo>,
    /// How the last action on the certificate went.
    pub ca_outcome: Option<Result<String, String>>,
    /// The capture view is shown in place of the open request.
    pub is_open: bool,
    pub settings: CaptureSettings,
    pub hosts_open: bool,
    pub rules: Vec<ProxyRule>,
    pub rules_open: bool,
    /// The rule being added or changed.
    pub rule_form: Option<RuleForm>,
    /// The calls that wait at a breakpoint; the first one is shown.
    pub paused: Vec<PausedForm>,
    pub running: Option<RunningProxy>,
    /// What signs for decrypted hosts, once it was needed.
    pub authority: Option<Arc<CertificateAuthority>>,
    /// Why the proxy doesn't run or doesn't decrypt.
    pub problem: Option<String>,
    /// Hosts whose clients refused the certificate, with the reason.
    pub refused: BTreeMap<String, String>,
    pub buffer: CaptureBuffer,
    pub search: CaptureSearch,
    /// The listed captures, oldest first.
    pub listed: Vec<u64>,
    pub selected: BTreeSet<u64>,
    /// The capture clicked last.
    pub focused: Option<u64>,
    pub detail: Option<ReadableCapture>,
    pub side: Side,
    pub credentials_shown: bool,
    pub menu: Option<CaptureMenu>,
    pub scroll_offset: f32,
    /// The list was scrolled away from its end, so new rows don't move it.
    pub is_scrolled_back: bool,
    pub last_id: u64,
    generation: u64,
}

impl CapturePanel {
    pub fn new(ca: Option<CaInfo>, rules: Vec<ProxyRule>) -> Self {
        Self {
            ca,
            rules,
            ..Self::default()
        }
    }

    pub fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }

    pub fn put(&mut self, capture: Capture) {
        self.last_id = self.last_id.max(capture.id);
        self.buffer.put(capture);
    }

    /// Lists what the search finds, and forgets the selected captures that
    /// are gone.
    pub fn refresh(&mut self) {
        self.listed = self
            .search
            .ids(self.buffer.iter().map(|capture| &**capture));
        let buffer = &self.buffer;
        self.selected.retain(|id| buffer.get(*id).is_some());
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
        self.listed.clear();
        self.selected.clear();
        self.focused = None;
        self.detail = None;
        self.is_scrolled_back = false;
        self.scroll_offset = 0.0;
    }

    /// Notes where the list was scrolled to. New rows move its end away, so
    /// only scrolling up counts as leaving the end.
    pub fn scrolled(&mut self, offset: f32, is_at_end: bool) {
        if is_at_end {
            self.is_scrolled_back = false;
        } else if offset < self.scroll_offset {
            self.is_scrolled_back = true;
        }
        self.scroll_offset = offset;
    }

    /// The selected captures that are listed, or every listed one when none
    /// is selected.
    pub fn chosen(&self) -> Vec<Arc<Capture>> {
        let is_chosen = |id: &&u64| self.selected.is_empty() || self.selected.contains(id);
        self.listed
            .iter()
            .filter(is_chosen)
            .filter_map(|id| self.buffer.get(*id).cloned())
            .collect()
    }

    /// Hands the proxy the settings as they are now.
    pub fn apply(&self) {
        let Some(running) = &self.running else {
            return;
        };
        running.server.set_filter(self.settings.filter());
        let interception = self
            .authority
            .as_ref()
            .filter(|_| self.settings.decrypts())
            .map(|ca| Interception {
                ca: Arc::clone(ca),
                hosts: self.settings.decrypt.clone(),
            });
        running.server.set_interception(interception);
    }

    pub fn port(&self) -> Option<u16> {
        self.running.as_ref().and_then(|running| running.port)
    }
}

/// The rows drawn of a list of `len`, so that thousands cost no more than a
/// screenful.
pub fn visible_rows(len: usize, offset: f32, viewport: f32, row: f32) -> std::ops::Range<usize> {
    const EXTRA: usize = 4;
    let first = (offset.max(0.0) / row).floor() as usize;
    let count = (viewport.max(0.0) / row).ceil() as usize + 1;
    let end = first.saturating_add(count + EXTRA).min(len);
    first.saturating_sub(EXTRA).min(end)..end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(id: u64) -> Capture {
        Capture {
            id,
            method: "GET".into(),
            url: format!("http://a.test/{id}"),
            ..Capture::default()
        }
    }

    #[test]
    fn only_a_screenful_of_rows_is_drawn() {
        assert_eq!(visible_rows(5_000, 0.0, 280.0, 28.0), 0..15);
        assert_eq!(visible_rows(5_000, 28_000.0, 280.0, 28.0), 996..1_015);
        assert_eq!(visible_rows(5_000, 139_720.0, 280.0, 28.0), 4_986..5_000);
        assert_eq!(visible_rows(3, 0.0, 280.0, 28.0), 0..3);
        assert_eq!(visible_rows(3, 9_000.0, 280.0, 28.0), 3..3);
        assert_eq!(visible_rows(0, 0.0, 0.0, 28.0), 0..0);
    }

    #[test]
    fn the_list_follows_new_rows_until_it_is_scrolled_up() {
        let mut panel = CapturePanel::default();
        panel.scrolled(100.0, true);
        panel.scrolled(100.0, false);
        assert!(!panel.is_scrolled_back, "rows were added below");
        panel.scrolled(40.0, false);
        assert!(panel.is_scrolled_back);
        panel.scrolled(200.0, true);
        assert!(!panel.is_scrolled_back);
    }

    #[test]
    fn the_buffer_trims_at_its_cap_and_the_list_with_it() {
        let mut panel = CapturePanel::default();
        let extra = 10;
        let cap = rustman_core::capture::MAX_CAPTURES as u64;
        panel.selected.insert(1);
        for id in 1..=cap + extra {
            panel.put(capture(id));
        }
        panel.refresh();
        assert_eq!(panel.listed.len() as u64, cap);
        assert_eq!(panel.listed.first(), Some(&(extra + 1)));
        assert!(
            panel.selected.is_empty(),
            "a dropped capture isn't selected"
        );
        assert_eq!(panel.last_id, cap + extra);
    }

    #[test]
    fn an_export_takes_the_selection_or_all_that_is_listed() {
        let mut panel = CapturePanel::default();
        for id in 1..=4 {
            panel.put(capture(id));
        }
        panel.refresh();
        let ids = |panel: &CapturePanel| -> Vec<u64> {
            panel.chosen().iter().map(|capture| capture.id).collect()
        };
        assert_eq!(ids(&panel), [1, 2, 3, 4]);
        panel.selected.insert(2);
        assert_eq!(ids(&panel), [2]);
        panel.selected.insert(4);
        assert_eq!(ids(&panel), [2, 4]);
    }

    #[test]
    fn a_body_is_shown_as_far_as_it_reads() {
        let shown = |bytes: &[u8], keep: usize, kind: &str| {
            let mut body = CapturedBody::default();
            body.add(bytes, keep);
            shown_body(&body, kind)
        };
        assert_eq!(shown(b"", 9, ""), (String::new(), None));
        assert_eq!(
            shown(b"{\"a\":1}", 99, "application/json"),
            ("{\n  \"a\": 1\n}".to_owned(), None)
        );
        let (text, note) = shown("a\u{e9}".as_bytes(), 2, "text/plain");
        assert_eq!(text, "a", "half a character is dropped");
        assert!(note.unwrap().contains("wasn't recorded"));
        let (text, note) = shown(&[0xff, 0xfe, 1], 99, "image/png");
        assert!(text.is_empty() && note.unwrap().contains("image/png"));
        let long = "\u{e9}".repeat(BODY_SHOWN);
        let (text, note) = shown(long.as_bytes(), usize::MAX, "text/plain");
        assert!(text.len() <= BODY_SHOWN && note.unwrap().contains("in a tab"));
    }

    #[test]
    fn credentials_of_both_sides_are_marked() {
        let row = |name: &str| (name.to_owned(), "v".to_owned());
        let detail = ReadableCapture::of(Capture {
            request_headers: vec![row("Authorization"), row("Accept")],
            response_headers: vec![row("Set-Cookie"), row("Date")],
            ..Capture::default()
        });
        let secret = |message: &ReadableMessage| -> Vec<bool> {
            message.headers.iter().map(|header| header.secret).collect()
        };
        assert_eq!(secret(&detail.request), [true, false]);
        assert_eq!(secret(&detail.response), [true, false]);
    }

    #[test]
    fn proxy_settings_are_written_for_each_shell() {
        assert_eq!(
            Shell::Posix.proxy_lines(8899).lines().next(),
            Some("export http_proxy=http://127.0.0.1:8899")
        );
        assert_eq!(
            Shell::PowerShell.proxy_lines(1).lines().last(),
            Some("$env:HTTPS_PROXY = \"http://127.0.0.1:1\"")
        );
        assert_eq!(
            Shell::Cmd.proxy_lines(1),
            "set HTTP_PROXY=http://127.0.0.1:1\nset HTTPS_PROXY=http://127.0.0.1:1\n"
        );
    }

    #[test]
    fn a_port_is_a_number_or_any_free_one() {
        let port = |text: &str| {
            CaptureSettings {
                port: text.into(),
                ..CaptureSettings::default()
            }
            .port_number()
        };
        assert_eq!(port(""), Ok(0));
        assert_eq!(port("8899"), Ok(8899));
        assert!(port("70000").is_err());
    }
}
