//! What an MQTT request connects with, listens to and publishes.

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MqttVersion {
    #[default]
    #[serde(rename = "3.1.1")]
    V3,
    #[serde(rename = "5")]
    V5,
}

impl MqttVersion {
    pub const ALL: [Self; 2] = [Self::V3, Self::V5];
}

impl fmt::Display for MqttVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::V3 => "3.1.1",
            Self::V5 => "5",
        })
    }
}

/// How hard the broker tries to deliver a message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Qos {
    #[default]
    AtMostOnce,
    AtLeastOnce,
    ExactlyOnce,
}

impl Qos {
    pub const ALL: [Self; 3] = [Self::AtMostOnce, Self::AtLeastOnce, Self::ExactlyOnce];
}

impl fmt::Display for Qos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AtMostOnce => "QoS 0",
            Self::AtLeastOnce => "QoS 1",
            Self::ExactlyOnce => "QoS 2",
        })
    }
}

/// How a typed payload becomes bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PayloadFormat {
    #[default]
    Text,
    Json,
    Hex,
}

impl PayloadFormat {
    pub const ALL: [Self; 3] = [Self::Text, Self::Json, Self::Hex];

    pub fn encode(self, typed: &str) -> Result<Vec<u8>, String> {
        match self {
            Self::Text => Ok(typed.as_bytes().to_vec()),
            Self::Json => serde_json::from_str::<serde::de::IgnoredAny>(typed)
                .map(|_| typed.as_bytes().to_vec())
                .map_err(|e| format!("The payload isn't valid JSON: {e}")),
            Self::Hex => from_hex(typed),
        }
    }
}

impl fmt::Display for PayloadFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Text => "Text",
            Self::Json => "JSON",
            Self::Hex => "Hex",
        })
    }
}

fn from_hex(typed: &str) -> Result<Vec<u8>, String> {
    let digits = typed
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| {
            c.to_digit(16)
                .and_then(|digit| u8::try_from(digit).ok())
                .ok_or_else(|| format!("The payload isn't hex: {c:?} is not a hex digit"))
        })
        .collect::<Result<Vec<u8>, String>>()?;
    let (pairs, []) = digits.as_chunks::<2>() else {
        return Err("The payload isn't hex: a byte is two digits".to_owned());
    };
    Ok(pairs.iter().map(|[high, low]| high << 4 | low).collect())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MqttMessage {
    pub topic: String,
    pub payload: String,
    pub format: PayloadFormat,
    pub qos: Qos,
    pub retain: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MqttSubscription {
    pub filter: String,
    pub qos: Qos,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MqttOptions {
    pub version: MqttVersion,
    /// Empty lets one be made up for each connection.
    pub client_id: String,
    pub username: String,
    pub password: String,
    pub clean_session: bool,
    /// Seconds; 0 never pings.
    pub keep_alive: u16,
    /// What the broker publishes when the connection breaks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub will: Option<MqttMessage>,
    pub subscriptions: Vec<MqttSubscription>,
    pub publish: MqttMessage,
}

impl Default for MqttOptions {
    fn default() -> Self {
        Self {
            version: MqttVersion::default(),
            client_id: String::new(),
            username: String::new(),
            password: String::new(),
            clean_session: true,
            keep_alive: 60,
            will: None,
            subscriptions: Vec::new(),
            publish: MqttMessage::default(),
        }
    }
}

impl MqttOptions {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Every text of it passed through `change`, to fill in variables.
    #[must_use]
    pub fn map_text(&self, change: impl Fn(&str) -> String) -> Self {
        let message = |message: &MqttMessage| MqttMessage {
            topic: change(&message.topic),
            payload: change(&message.payload),
            ..*message
        };
        Self {
            version: self.version,
            client_id: change(&self.client_id),
            username: change(&self.username),
            password: change(&self.password),
            clean_session: self.clean_session,
            keep_alive: self.keep_alive,
            will: self.will.as_ref().map(message),
            subscriptions: self
                .subscriptions
                .iter()
                .map(|subscription| MqttSubscription {
                    filter: change(&subscription.filter),
                    ..*subscription
                })
                .collect(),
            publish: message(&self.publish),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payloads_encode_by_format() {
        assert_eq!(PayloadFormat::Text.encode("é").unwrap(), "é".as_bytes());
        assert_eq!(PayloadFormat::Json.encode("{ }").unwrap(), b"{ }");
        assert!(PayloadFormat::Json.encode("{").is_err());
        assert_eq!(
            PayloadFormat::Hex.encode("00 fF\n1a").unwrap(),
            [0, 255, 26]
        );
        assert!(PayloadFormat::Hex.encode("abc").is_err());
        assert!(PayloadFormat::Hex.encode("é0").is_err());
    }

    #[test]
    fn every_text_is_mapped() {
        let message = MqttMessage {
            topic: "x".into(),
            payload: "x".into(),
            ..MqttMessage::default()
        };
        let options = MqttOptions {
            client_id: "x".into(),
            username: "x".into(),
            password: "x".into(),
            will: Some(message.clone()),
            subscriptions: vec![MqttSubscription {
                filter: "x".into(),
                ..MqttSubscription::default()
            }],
            publish: message,
            ..MqttOptions::default()
        };
        let mapped = serde_json::to_string(&options.map_text(|_| "y".into())).unwrap();
        assert!(!mapped.contains("\"x\""), "{mapped}");
        assert_eq!(mapped.matches("\"y\"").count(), 8);
    }
}
