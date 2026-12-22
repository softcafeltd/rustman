use serde::{Deserialize, Serialize};

/// What a request speaks. Requests saved before this field existed have none
/// and read as [`Protocol::Http`]; see [`Protocol::or_from_url`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Protocol {
    #[default]
    Http,
    WebSocket,
    SocketIo,
    Mqtt,
    Grpc,
}

impl Protocol {
    /// Whether its requests open a connection that is written to while it
    /// lasts. WebSocket has an editor of its own.
    pub fn is_live(self) -> bool {
        matches!(self, Self::SocketIo | Self::Mqtt)
    }

    pub fn is_http(&self) -> bool {
        *self == Self::Http
    }

    /// Whether a request is sent and answered as one exchange, so that it can
    /// be part of a run. The others stay connected until they are closed.
    pub fn answers_once(self) -> bool {
        matches!(self, Self::Http | Self::Grpc)
    }

    /// A request that names no protocol of its own is a WebSocket one when
    /// its URL says so.
    #[must_use]
    pub fn or_from_url(self, url: &str) -> Self {
        let has_scheme = |scheme: &str| {
            url.trim_start()
                .get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        };
        if self.is_http() && (has_scheme("ws://") || has_scheme("wss://")) {
            Self::WebSocket
        } else {
            self
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Http => "HTTP",
            Self::WebSocket => "WebSocket",
            Self::SocketIo => "Socket.IO",
            Self::Mqtt => "MQTT",
            Self::Grpc => "gRPC",
        }
    }

    /// What stands where an HTTP request shows its method.
    pub fn badge(self) -> Option<&'static str> {
        match self {
            Self::Http => None,
            Self::WebSocket => Some("WS"),
            Self::SocketIo => Some("SIO"),
            Self::Mqtt => Some("MQTT"),
            Self::Grpc => Some("gRPC"),
        }
    }
}

/// `url` with the scheme a socket needs, for an address that was typed as an
/// HTTP one or without a scheme.
pub fn socket_url(url: &str) -> String {
    for (http, socket) in [("https://", "wss://"), ("http://", "ws://")] {
        if let Some(start) = url.get(..http.len())
            && start.eq_ignore_ascii_case(http)
        {
            return format!("{socket}{}", &url[http.len()..]);
        }
    }
    url.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_addresses_become_socket_ones() {
        assert_eq!(socket_url("HTTP://h:1/x"), "ws://h:1/x");
        assert_eq!(socket_url("https://h"), "wss://h");
        assert_eq!(socket_url("wss://h/http://"), "wss://h/http://");
        assert_eq!(socket_url("é"), "é");
    }

    #[test]
    fn a_socket_url_makes_a_plain_request_a_websocket_one() {
        for url in ["ws://h", "WSS://h/x", "  ws://h"] {
            assert_eq!(Protocol::Http.or_from_url(url), Protocol::WebSocket);
            assert_eq!(Protocol::Mqtt.or_from_url(url), Protocol::Mqtt);
        }
        for url in ["", "w", "http://h", "{{base}}", "wsé://h"] {
            assert_eq!(Protocol::Http.or_from_url(url), Protocol::Http);
            assert_eq!(Protocol::WebSocket.or_from_url(url), Protocol::WebSocket);
        }
    }
}
