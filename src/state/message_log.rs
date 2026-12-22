//! The messages of a live connection: what arrived or was sent, newest last,
//! with a filter, a pause and one message open in full.

use std::collections::VecDeque;

use iced::widget::text_editor;
use rustman_core::text::head_capped;
use rustman_http::grpc::Outbox;
use tokio_util::sync::CancellationToken;

/// Messages kept; older ones make room for new ones.
pub const MAX_MESSAGES: usize = 10_000;
/// Text kept of all messages together.
const MAX_BYTES: usize = 10_000_000;
/// How much of a message its row shows.
const PREVIEW_BYTES: usize = 256;
/// How much of a message the detail shows; copying takes all of it.
const DETAIL_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub at_ms: i64,
    pub is_sent: bool,
    /// What names the message: an event name, a topic.
    pub label: String,
    pub text: String,
    /// More about it: an id, a delivery setting.
    pub note: String,
}

impl LogEntry {
    fn size(&self) -> usize {
        self.label.len() + self.text.len() + self.note.len()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRow {
    pub seq: u64,
    pub time: String,
    pub preview: String,
    pub entry: LogEntry,
}

impl LogRow {
    fn new(seq: u64, entry: LogEntry) -> Self {
        let time = chrono::DateTime::from_timestamp_millis(entry.at_ms)
            .unwrap_or_default()
            .with_timezone(&chrono::Local)
            .format("%H:%M:%S%.3f")
            .to_string();
        let head = head_capped(&entry.text, PREVIEW_BYTES);
        let mut preview = head.replace(['\r', '\n', '\t'], " ");
        if head.len() < entry.text.len() {
            preview.push('…');
        }
        Self {
            seq,
            time,
            preview,
            entry,
        }
    }

    /// `filter` is lowercase.
    fn matches(&self, filter: &str) -> bool {
        filter.is_empty()
            || self.entry.label.to_lowercase().contains(filter)
            || self.entry.text.to_lowercase().contains(filter)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum LogPhase {
    Connecting,
    /// It never opened.
    Failed(String),
    #[default]
    Live,
    Stopped,
    /// The other side ended it.
    Ended,
    Broken(String),
}

pub struct OpenMessage {
    pub seq: u64,
    pub label: String,
    pub detail: text_editor::Content,
    pub copied: String,
}

#[derive(Default)]
pub struct MessageLog {
    pub phase: LogPhase,
    pub filter: String,
    pub is_paused: bool,
    pub is_scrolled_back: bool,
    pub scroll_offset: f32,
    pub open: Option<OpenMessage>,
    rows: VecDeque<LogRow>,
    /// The rows the list shows, by their `seq`.
    listed: VecDeque<u64>,
    received: u64,
    size: usize,
}

impl MessageLog {
    pub fn in_phase(phase: LogPhase) -> Self {
        Self {
            phase,
            ..Self::default()
        }
    }

    pub fn push(&mut self, entry: LogEntry) {
        self.size += entry.size();
        let row = LogRow::new(self.received, entry);
        self.received += 1;
        if !self.is_paused && row.matches(&self.filter.to_lowercase()) {
            self.listed.push_back(row.seq);
        }
        self.rows.push_back(row);
        while self.rows.len() > MAX_MESSAGES || (self.size > MAX_BYTES && self.rows.len() > 1) {
            let Some(oldest) = self.rows.pop_front() else {
                break;
            };
            self.size -= oldest.entry.size();
            if self.listed.front() == Some(&oldest.seq) {
                self.listed.pop_front();
            }
        }
    }

    pub fn received(&self) -> u64 {
        self.received
    }

    pub fn listed_len(&self) -> usize {
        self.listed.len()
    }

    pub fn listed(&self, range: std::ops::Range<usize>) -> impl Iterator<Item = &LogRow> {
        self.listed.range(range).filter_map(|seq| self.row(*seq))
    }

    fn row(&self, seq: u64) -> Option<&LogRow> {
        let first = self.rows.front()?.seq;
        self.rows
            .get(usize::try_from(seq.checked_sub(first)?).ok()?)
    }

    pub fn set_filter(&mut self, filter: String) {
        self.filter = filter;
        self.list_again();
    }

    /// While paused the list stands still; what arrives is still kept.
    pub fn set_paused(&mut self, is_paused: bool) {
        self.is_paused = is_paused;
        if !is_paused {
            self.list_again();
        }
    }

    fn list_again(&mut self) {
        let filter = self.filter.to_lowercase();
        self.listed = self
            .rows
            .iter()
            .filter(|row| row.matches(&filter))
            .map(|row| row.seq)
            .collect();
    }

    pub fn open(&mut self, seq: u64) {
        self.open = self.row(seq).map(|row| {
            let pretty = serde_json::from_str::<serde_json::Value>(&row.entry.text)
                .ok()
                .filter(|value| value.is_object() || value.is_array())
                .and_then(|value| serde_json::to_string_pretty(&value).ok());
            let copied = pretty.unwrap_or_else(|| row.entry.text.clone());
            OpenMessage {
                seq,
                label: row.entry.label.clone(),
                detail: text_editor::Content::with_text(head_capped(&copied, DETAIL_BYTES)),
                copied,
            }
        });
    }

    /// The list follows new rows until it is scrolled up by hand.
    pub fn scrolled(&mut self, offset: f32, is_at_end: bool) {
        if is_at_end {
            self.is_scrolled_back = false;
        } else if offset < self.scroll_offset {
            self.is_scrolled_back = true;
        }
        self.scroll_offset = offset;
    }
}

/// A response that arrives as a stream of events, or as the messages of a
/// gRPC call.
pub struct LiveStream {
    /// The send it belongs to.
    pub generation: u64,
    pub status: u16,
    /// "200 OK"; empty for a call, which has none until it ends.
    pub status_text: String,
    pub is_call: bool,
    /// Sends messages until it is dropped, which ends the stream.
    pub outbox: Option<Outbox>,
    pub stop: CancellationToken,
    pub log: MessageLog,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str, text: &str) -> LogEntry {
        LogEntry {
            is_sent: false,
            at_ms: 0,
            label: label.into(),
            text: text.into(),
            note: String::new(),
        }
    }

    fn texts(log: &MessageLog) -> Vec<&str> {
        log.listed(0..log.listed_len())
            .map(|row| row.entry.text.as_str())
            .collect()
    }

    #[test]
    fn a_filter_lists_matching_labels_and_texts_as_they_arrive() {
        let mut log = MessageLog::default();
        log.push(entry("tick", "one"));
        log.push(entry("order", "two"));
        log.set_filter("TICK".into());
        assert_eq!(texts(&log), ["one"]);
        log.push(entry("order", "three"));
        log.push(entry("order", "a Tick"));
        assert_eq!(texts(&log), ["one", "a Tick"]);
        log.set_filter(String::new());
        assert_eq!(log.listed_len(), 4);
    }

    #[test]
    fn a_paused_list_stands_still_and_catches_up() {
        let mut log = MessageLog::default();
        log.push(entry("", "one"));
        log.set_paused(true);
        log.push(entry("", "two"));
        assert_eq!((texts(&log), log.received()), (vec!["one"], 2));
        log.set_paused(false);
        assert_eq!(texts(&log), ["one", "two"]);
    }

    #[test]
    fn the_oldest_messages_make_room() {
        let mut log = MessageLog::default();
        for n in 0..MAX_MESSAGES + 5 {
            log.push(entry("", &n.to_string()));
        }
        assert_eq!(log.listed_len(), MAX_MESSAGES);
        assert_eq!(texts(&log)[0], "5");
        log.open(2);
        assert!(log.open.is_none(), "gone");
        for _ in 0..3 {
            log.push(entry("", &"x".repeat(MAX_BYTES / 2)));
        }
        assert_eq!(log.listed_len(), 2, "by size too");
    }

    #[test]
    fn json_opens_pretty_and_a_row_is_one_short_line() {
        let mut log = MessageLog::default();
        log.push(entry("", "{\"a\":\n1}"));
        log.push(entry("", &"é".repeat(PREVIEW_BYTES)));
        let previews: Vec<&str> = log.listed(0..2).map(|r| r.preview.as_str()).collect();
        assert_eq!(previews[0], "{\"a\": 1}");
        assert!(previews[1].ends_with("é…"));
        log.open(0);
        assert_eq!(log.open.as_ref().unwrap().copied, "{\n  \"a\": 1\n}");
        log.open(1);
        assert_eq!(
            log.open.as_ref().unwrap().copied.chars().count(),
            PREVIEW_BYTES
        );
    }
}
