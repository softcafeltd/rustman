//! Server-Sent Events: the `text/event-stream` format.

/// One event of a stream, as the server sent it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// Empty when the server named none, which means `message`.
    pub event: String,
    pub data: String,
    /// The last id the stream had set when this event arrived.
    pub id: String,
    /// The reconnection time this event set, in milliseconds.
    pub retry: Option<u64>,
}

impl SseEvent {
    pub fn name(&self) -> &str {
        if self.event.is_empty() {
            "message"
        } else {
            &self.event
        }
    }

    pub fn size(&self) -> usize {
        self.event.len() + self.data.len() + self.id.len()
    }
}

pub fn is_event_stream(content_type: &str) -> bool {
    content_type
        .split(';')
        .next()
        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("text/event-stream"))
}

/// Reads events out of a stream that arrives in pieces cut anywhere, inside
/// a line or a character included.
#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    after_cr: bool,
    started: bool,
    pending: SseEvent,
    has_data: bool,
    last_id: String,
    kept: usize,
    limit: Option<usize>,
}

impl SseParser {
    /// Keeps at most `limit` bytes of an event that never ends; what comes
    /// after that is dropped until the event is over.
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit: Some(limit),
            ..Self::default()
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        let mut events = Vec::new();
        for &byte in bytes {
            let follows_cr = std::mem::take(&mut self.after_cr);
            match byte {
                b'\n' if follows_cr => {}
                b'\n' | b'\r' => {
                    self.after_cr = byte == b'\r';
                    events.extend(self.end_line());
                }
                _ if self.limit.is_some_and(|limit| self.kept >= limit) => {}
                _ => {
                    self.kept += 1;
                    self.line.push(byte);
                }
            }
        }
        events
    }

    fn end_line(&mut self) -> Option<SseEvent> {
        let line = std::mem::take(&mut self.line);
        let mut line = line.as_slice();
        if !std::mem::replace(&mut self.started, true) {
            line = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line);
        }
        if line.is_empty() {
            return self.end_event();
        }
        let text = String::from_utf8_lossy(line);
        let (field, value) = text.split_once(':').unwrap_or((&text, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => value.clone_into(&mut self.pending.event),
            "data" => {
                if std::mem::replace(&mut self.has_data, true) {
                    self.pending.data.push('\n');
                }
                self.pending.data.push_str(value);
            }
            "id" if !value.contains('\0') => value.clone_into(&mut self.last_id),
            "retry" if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                self.pending.retry = value.parse().ok();
            }
            _ => {}
        }
        None
    }

    /// An event without data is not one, but the id it set stays.
    fn end_event(&mut self) -> Option<SseEvent> {
        self.kept = 0;
        let mut event = std::mem::take(&mut self.pending);
        if !std::mem::take(&mut self.has_data) {
            return None;
        }
        event.id.clone_from(&self.last_id);
        Some(event)
    }
}

/// Every complete event in `body`.
pub fn parse(body: &str) -> Vec<SseEvent> {
    SseParser::default().push(body.as_bytes())
}

/// `events` in the stream format; [`parse`] reads them back.
pub fn to_text<'a>(events: impl IntoIterator<Item = &'a SseEvent>) -> String {
    let mut text = String::new();
    let mut last_id = "";
    for event in events {
        if event.id != last_id {
            text.push_str(&format!("id: {}\n", event.id));
            last_id = &event.id;
        }
        if !event.event.is_empty() {
            text.push_str(&format!("event: {}\n", event.event));
        }
        if let Some(retry) = event.retry {
            text.push_str(&format!("retry: {retry}\n"));
        }
        for line in event.data.split('\n') {
            text.push_str(&format!("data: {line}\n"));
        }
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(event: &str, data: &str, id: &str) -> SseEvent {
        SseEvent {
            event: event.into(),
            data: data.into(),
            id: id.into(),
            retry: None,
        }
    }

    #[test]
    fn events_carry_their_name_data_lines_and_the_last_id() {
        let body = "\u{feff}: hello\n\nid: 7\nevent: tick\ndata: a\ndata:b\ndata\n\ndata: {\"x\":1}\n\n\
                    event: nothing\n\nid\ndata:  two spaces\n\ndata: unfinished\n";
        assert_eq!(
            parse(body),
            [
                event("tick", "a\nb\n", "7"),
                event("", "{\"x\":1}", "7"),
                event("", " two spaces", ""),
            ]
        );
        assert_eq!(parse(body)[1].name(), "message");
    }

    #[test]
    fn every_line_ending_works_wherever_the_stream_is_cut() {
        let body = "data: é1\r\n\r\ndata: 2\r\rretry: 50\nretry: x\ndata: 3\n\n".as_bytes();
        let whole = SseParser::default().push(body);
        let data: Vec<_> = whole.iter().map(|e| e.data.as_str()).collect();
        assert_eq!(data, ["é1", "2", "3"]);
        assert_eq!(whole[2].retry, Some(50));
        for cut in 0..=body.len() {
            let mut parser = SseParser::default();
            let mut events = parser.push(&body[..cut]);
            events.extend(parser.push(&body[cut..]));
            assert_eq!(events, whole, "cut at {cut}");
        }
    }

    #[test]
    fn an_endless_event_stops_growing_and_the_next_one_is_whole() {
        let mut parser = SseParser::with_limit(16);
        assert!(parser.push(b"data: ").is_empty());
        for _ in 0..1000 {
            assert!(parser.push(&[b'x'; 100]).is_empty());
        }
        let events = parser.push(b"\n\ndata: ok\n\n");
        assert_eq!(events[0].data, "x".repeat(10));
        assert_eq!(events[1].data, "ok");
    }

    #[test]
    fn written_events_read_back() {
        let mut events = vec![
            event("", "a\n\nb", ""),
            event("x", "", "1"),
            event("", "c", ""),
        ];
        events[1].retry = Some(9);
        assert_eq!(parse(&to_text(&events)), events);
    }

    #[test]
    fn the_content_type_may_carry_parameters() {
        assert!(is_event_stream("Text/Event-Stream; charset=utf-8"));
        assert!(!is_event_stream("text/event-streams"));
        assert!(!is_event_stream(""));
    }
}
