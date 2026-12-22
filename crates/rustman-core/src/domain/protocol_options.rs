use serde::{Deserialize, Serialize};

use super::grpc::GrpcOptions;
use super::mqtt::MqttOptions;

/// What a request needs beyond its URL when it isn't an HTTP one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtocolOptions {
    #[serde(skip_serializing_if = "SocketIoOptions::is_default")]
    pub socket_io: SocketIoOptions,
    #[serde(skip_serializing_if = "MqttOptions::is_default")]
    pub mqtt: MqttOptions,
    #[serde(skip_serializing_if = "GrpcOptions::is_default")]
    pub grpc: GrpcOptions,
}

impl ProtocolOptions {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The fields that hold credentials.
    pub fn credentials(&mut self) -> impl Iterator<Item = &mut String> {
        [&mut self.socket_io.auth, &mut self.mqtt.password].into_iter()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SocketIoOptions {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub namespace: String,
    /// JSON the server gets on connecting; often a token.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub auth: String,
    /// The events to show, separated by commas; empty shows every one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub listen: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub emit_event: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub emit_args: String,
}

impl SocketIoOptions {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn shows(&self, event: &str) -> bool {
        let mut names = self
            .listen
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .peekable();
        names.peek().is_none() || names.any(|name| name == event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_show_by_name_or_all() {
        let mut options = SocketIoOptions::default();
        assert!(options.shows("x"));
        options.listen = " , ".into();
        assert!(options.shows("x"));
        options.listen = "news, chat".into();
        assert!(options.shows("chat") && !options.shows("x"));
    }
}
