//! MQTT 3.1.1 and 5 sessions over TCP or TLS.
//!
//! `rumqttc` supplies the packets and the bookkeeping of acknowledgements.
//! Its own client is not used: with TLS it brings an outdated certificate
//! library, and it reconnects by itself, which would hide what a broker does.

#[cfg(feature = "mqtt")]
mod session;
#[cfg(feature = "mqtt")]
mod v3;
#[cfg(feature = "mqtt")]
mod v5;

use rustman_core::domain::mqtt::{MqttOptions, Qos};
use tokio::sync::mpsc;

use crate::client::ClientOptions;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqttEvent {
    Message {
        topic: String,
        payload: Vec<u8>,
        qos: Qos,
        retain: bool,
    },
    /// The broker's answer to a subscription; no `QoS` when it was refused.
    Subscribed {
        filter: String,
        granted: Option<Qos>,
    },
    /// The session is over, with the reason when nobody asked for it.
    Closed(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqttCommand {
    Publish {
        topic: String,
        payload: Vec<u8>,
        qos: Qos,
        retain: bool,
    },
    Subscribe {
        filter: String,
        qos: Qos,
    },
    Unsubscribe {
        filter: String,
    },
}

/// The sending half of a session. The session ends when it is dropped.
#[derive(Debug, Clone)]
pub struct MqttHandle {
    commands: mpsc::Sender<MqttCommand>,
}

impl MqttHandle {
    /// `false` when the session is over.
    pub async fn send(&self, command: MqttCommand) -> bool {
        self.commands.send(command).await.is_ok()
    }
}

/// Opens a session with the broker at `address` (`mqtt://` or `mqtts://`)
/// and subscribes to what `options` enables.
#[cfg(feature = "mqtt")]
pub async fn connect(
    address: &str,
    options: MqttOptions,
    client: &ClientOptions,
) -> Result<(MqttHandle, mpsc::Receiver<MqttEvent>), String> {
    session::connect(address, options, client).await
}

#[cfg(not(feature = "mqtt"))]
#[expect(clippy::unused_async, reason = "the same signature as with MQTT")]
pub async fn connect(
    _address: &str,
    _options: MqttOptions,
    _client: &ClientOptions,
) -> Result<(MqttHandle, mpsc::Receiver<MqttEvent>), String> {
    Err("This build has no MQTT support.".to_owned())
}

/// Whether `topic` can be published to.
pub fn check_topic(topic: &str) -> Result<(), String> {
    if topic.is_empty() {
        return Err("Name the topic to publish to.".to_owned());
    }
    if topic.contains(['+', '#', '\0']) {
        return Err("A topic to publish to can't hold +, # or a null character.".to_owned());
    }
    check_length(topic)
}

/// Whether `filter` can be subscribed to: `+` stands for one whole level and
/// `#` for all that follow.
pub fn check_filter(filter: &str) -> Result<(), String> {
    if filter.is_empty() {
        return Err("Name the topic to subscribe to.".to_owned());
    }
    let mut levels = filter.split('/').peekable();
    while let Some(level) = levels.next() {
        let is_wildcard = matches!(level, "+" | "#");
        let is_misplaced = level == "#" && levels.peek().is_some();
        if is_misplaced || (!is_wildcard && level.contains(['+', '#', '\0'])) {
            return Err(format!(
                "{filter:?} can't be subscribed to: + must be a whole level, and # the last one."
            ));
        }
    }
    check_length(filter)
}

fn check_length(topic: &str) -> Result<(), String> {
    if topic.len() > usize::from(u16::MAX) {
        return Err("A topic is at most 65,535 bytes long.".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topics_and_filters_are_checked() {
        for good in ["a", "a/b", "/", "é/ü", "$SYS/x"] {
            assert!(check_topic(good).is_ok() && check_filter(good).is_ok());
        }
        for bad in ["", "a/+", "#"] {
            assert!(check_topic(bad).is_err(), "{bad}");
        }
        for good in ["#", "+", "a/+/b", "a/#", "+/+/#"] {
            assert!(check_filter(good).is_ok(), "{good}");
        }
        for bad in ["", "a#", "a/#/b", "a+/b", "+a"] {
            assert!(check_filter(bad).is_err(), "{bad}");
        }
        let long = "a".repeat(70_000);
        assert!(check_topic(&long).is_err() && check_filter(&long).is_err());
    }
}
