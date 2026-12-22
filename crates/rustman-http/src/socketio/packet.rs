//! Socket.IO v4 packets inside Engine.IO v4 text messages.

use serde_json::Value;

/// One Engine.IO text message.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Frame {
    Open {
        silence_ms: u64,
    },
    Close,
    Ping,
    Packet(Packet),
    /// Nothing this client acts on.
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Packet {
    Connected {
        sid: String,
    },
    Refused {
        reason: String,
    },
    Disconnected,
    Event {
        id: Option<u64>,
        args: Vec<Value>,
    },
    Ack {
        id: u64,
        args: Vec<Value>,
    },
    /// Announces attachments that follow as binary messages.
    Binary,
}

/// The longest a server stays silent when it doesn't say.
const DEFAULT_SILENCE_MS: u64 = 45_000;

/// Reads `text` as sent to `namespace`. A packet for another namespace or
/// one that makes no sense is [`Frame::Other`].
pub(super) fn decode(text: &str, namespace: &str) -> Frame {
    let mut chars = text.chars();
    let kind = chars.next();
    let rest = chars.as_str();
    match kind {
        Some('0') => {
            let open: Value = serde_json::from_str(rest).unwrap_or_default();
            let ms = |name: &str| open.get(name).and_then(Value::as_u64);
            Frame::Open {
                silence_ms: ms("pingInterval")
                    .zip(ms("pingTimeout"))
                    .map_or(DEFAULT_SILENCE_MS, |(interval, timeout)| {
                        interval.saturating_add(timeout)
                    }),
            }
        }
        Some('1') => Frame::Close,
        Some('2') => Frame::Ping,
        Some('4') => packet(rest, namespace).map_or(Frame::Other, Frame::Packet),
        _ => Frame::Other,
    }
}

fn packet(text: &str, namespace: &str) -> Option<Packet> {
    let mut chars = text.chars();
    let kind = chars.next()?;
    let mut rest = chars.as_str();
    let is_binary = matches!(kind, '5' | '6');
    if is_binary {
        let (attachments, after) = rest.split_once('-')?;
        attachments.parse::<u32>().ok()?;
        rest = after;
    }
    let mut target = "/";
    if rest.starts_with('/') {
        let (name, after) = rest.split_once(',').unwrap_or((rest, ""));
        target = name.split('?').next().unwrap_or(name);
        rest = after;
    }
    if target != namespace {
        return None;
    }
    if is_binary {
        return Some(Packet::Binary);
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (id, data) = rest.split_at(digits);
    let id: Option<u64> = id.parse().ok();
    let data: Value = serde_json::from_str(data).unwrap_or_default();
    match kind {
        '0' => Some(Packet::Connected {
            sid: text_of(&data, "sid").unwrap_or_default(),
        }),
        '1' => Some(Packet::Disconnected),
        '2' => match data {
            Value::Array(args) if !args.is_empty() => Some(Packet::Event { id, args }),
            _ => None,
        },
        '3' => match (id, data) {
            (Some(id), Value::Array(args)) => Some(Packet::Ack { id, args }),
            _ => None,
        },
        '4' => Some(Packet::Refused {
            reason: text_of(&data, "message").unwrap_or_else(|| data.to_string()),
        }),
        _ => None,
    }
}

fn text_of(data: &Value, name: &str) -> Option<String> {
    data.get(name).and_then(Value::as_str).map(str::to_owned)
}

pub(super) const PONG: &str = "3";

pub(super) fn connect(namespace: &str, auth: Option<&Value>) -> String {
    let auth = auth.map_or_else(String::new, Value::to_string);
    format!("40{}{auth}", prefix(namespace))
}

pub(super) fn disconnect(namespace: &str) -> String {
    format!("41{}", prefix(namespace))
}

pub(super) fn event(namespace: &str, id: Option<u64>, name: &str, args: Vec<Value>) -> String {
    let id = id.map_or_else(String::new, |id| id.to_string());
    let data: Vec<Value> = std::iter::once(Value::from(name)).chain(args).collect();
    format!("42{}{id}{}", prefix(namespace), Value::Array(data))
}

fn prefix(namespace: &str) -> String {
    if namespace == "/" {
        String::new()
    } else {
        format!("{namespace},")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn packets_read_with_their_namespace_and_id() {
        assert_eq!(
            decode(r#"0{"sid":"a","pingInterval":100,"pingTimeout":50}"#, "/"),
            Frame::Open { silence_ms: 150 }
        );
        assert_eq!(
            decode(r#"40/admin,{"sid":"b"}"#, "/admin"),
            Frame::Packet(Packet::Connected { sid: "b".into() })
        );
        assert_eq!(
            decode(r#"42/admin,12["news",{"a":1}]"#, "/admin"),
            Frame::Packet(Packet::Event {
                id: Some(12),
                args: vec![json!("news"), json!({"a": 1})],
            })
        );
        assert_eq!(
            decode("431[]", "/"),
            Frame::Packet(Packet::Ack {
                id: 1,
                args: vec![]
            })
        );
        assert_eq!(
            decode(r#"44{"message":"no"}"#, "/"),
            Frame::Packet(Packet::Refused {
                reason: "no".into()
            })
        );
        assert_eq!(
            decode(r#"451-["file",{"_placeholder":true,"num":0}]"#, "/"),
            Frame::Packet(Packet::Binary)
        );
        assert_eq!(decode(r#"42["news"]"#, "/admin"), Frame::Other);
        assert_eq!(
            (decode("2", "/"), decode("1", "/")),
            (Frame::Ping, Frame::Close)
        );
    }

    #[test]
    fn nonsense_is_ignored() {
        for text in [
            "",
            "é",
            "4",
            "42",
            "42[]",
            "42{}",
            "43[]",
            "45",
            "45é-",
            "4299999999999999999999999[]",
            "42/é",
            "0",
            "0[",
            "49",
            "40/x",
        ] {
            let frame = decode(text, "/");
            assert!(
                matches!(frame, Frame::Other | Frame::Open { silence_ms: 45_000 }),
                "{text}: {frame:?}"
            );
        }
    }

    #[test]
    fn what_is_written_reads_back() {
        assert_eq!(connect("/", None), "40");
        assert_eq!(
            connect("/a", Some(&json!({"token": "t"}))),
            r#"40/a,{"token":"t"}"#
        );
        assert_eq!(disconnect("/a"), "41/a,");
        let written = event("/a", Some(3), "say", vec![json!("hi"), json!(2)]);
        assert_eq!(written, r#"42/a,3["say","hi",2]"#);
        assert!(matches!(
            decode(&written, "/a"),
            Frame::Packet(Packet::Event { id: Some(3), .. })
        ));
    }
}
