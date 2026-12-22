use std::sync::Arc;
use std::time::Duration;

use bytes::BytesMut;
use rustls::pki_types::ServerName;
use rustman_core::domain::mqtt::{MqttMessage, MqttOptions, MqttVersion, Qos};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};
use tokio_rustls::TlsConnector;

use super::{MqttCommand, MqttEvent, MqttHandle, check_filter, check_topic, v3, v5};
use crate::client::ClientOptions;
use crate::tls;

const EVENT_BUFFER: usize = 256;
const COMMAND_BUFFER: usize = 64;
const HANDSHAKE_PATIENCE: Duration = Duration::from_secs(20);
/// The largest packet taken from a broker.
pub(super) const MAX_PACKET: u32 = 16 * 1024 * 1024;
/// Messages and subscriptions that may wait for an acknowledgement at once.
pub(super) const MAX_UNANSWERED: u16 = 1_000;

/// What a packet from the broker means.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Incoming {
    Accepted {
        /// Seconds the broker wants instead of what was asked for.
        keep_alive: Option<u16>,
    },
    Event(MqttEvent),
    /// Handled, with nothing to tell.
    Quiet,
}

/// One version of the protocol. Bytes for the broker are added to `out`.
pub(super) trait Dialect: Send {
    fn connect(
        &mut self,
        options: &MqttOptions,
        will: Option<Will>,
        out: &mut BytesMut,
    ) -> Result<(), String>;
    fn send(&mut self, command: MqttCommand, out: &mut BytesMut) -> Result<(), String>;
    /// Whether nothing more may be sent until the broker acknowledges some.
    fn is_full(&self) -> bool;
    fn ping(&mut self, out: &mut BytesMut) -> Result<(), String>;
    fn disconnect(&mut self, out: &mut BytesMut);
    /// Takes the next whole packet off `input`; `None` until there is one.
    fn read(
        &mut self,
        input: &mut BytesMut,
        out: &mut BytesMut,
    ) -> Result<Option<Incoming>, String>;
}

pub(super) struct Will {
    pub(super) topic: String,
    pub(super) payload: Vec<u8>,
    pub(super) qos: Qos,
    pub(super) retain: bool,
}

impl TryFrom<&MqttMessage> for Will {
    type Error = String;

    fn try_from(message: &MqttMessage) -> Result<Self, String> {
        check_topic(&message.topic).map_err(|e| format!("Last will: {e}"))?;
        let payload = message
            .format
            .encode(&message.payload)
            .map_err(|e| format!("Last will: {e}"))?;
        if payload.len() > usize::from(u16::MAX) {
            return Err("Last will: the payload is at most 65,535 bytes long.".to_owned());
        }
        Ok(Self {
            topic: message.topic.clone(),
            payload,
            qos: message.qos,
            retain: message.retain,
        })
    }
}

pub(super) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

#[derive(Debug, PartialEq, Eq)]
struct Address {
    host: String,
    port: u16,
    is_encrypted: bool,
}

fn address(typed: &str) -> Result<Address, String> {
    let typed = typed.trim();
    let whole = if typed.contains("://") {
        typed.to_owned()
    } else {
        format!("mqtt://{typed}")
    };
    let url = reqwest::Url::parse(&whole).map_err(|e| format!("Invalid address {typed}: {e}"))?;
    let is_encrypted = match url.scheme() {
        "mqtt" | "tcp" => false,
        "mqtts" | "ssl" | "tls" => true,
        other => {
            return Err(format!(
                "MQTT can't use {other}:// addresses. Use mqtt:// or mqtts://."
            ));
        }
    };
    let host = url
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| format!("{typed} names no host"))?;
    Ok(Address {
        host: host.trim_matches(['[', ']']).to_owned(),
        port: url.port().unwrap_or(if is_encrypted { 8883 } else { 1883 }),
        is_encrypted,
    })
}

async fn open(address: &Address, client: &ClientOptions) -> Result<Box<dyn Stream>, String> {
    let tcp = TcpStream::connect((address.host.as_str(), address.port))
        .await
        .map_err(|e| format!("Can't reach {}:{}: {e}", address.host, address.port))?;
    let _ = tcp.set_nodelay(true);
    if !address.is_encrypted {
        return Ok(Box::new(tcp));
    }
    let name = ServerName::try_from(address.host.clone())
        .map_err(|e| format!("Invalid host {}: {e}", address.host))?;
    let config = tls::client_config(client)?;
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
        .map_err(|e| format!("TLS with {} failed: {e}", address.host))?;
    Ok(Box::new(stream))
}

pub(super) async fn connect(
    typed: &str,
    mut options: MqttOptions,
    client: &ClientOptions,
) -> Result<(MqttHandle, mpsc::Receiver<MqttEvent>), String> {
    let address = address(typed)?;
    let will = options.will.as_ref().map(Will::try_from).transpose()?;
    options.subscriptions.retain(|s| s.enabled);
    for subscription in &options.subscriptions {
        check_filter(&subscription.filter)?;
    }
    if options.client_id.is_empty() {
        options.client_id = format!(
            "rustman-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..12]
        );
    }
    let mut dialect: Box<dyn Dialect> = match options.version {
        MqttVersion::V3 => Box::new(v3::V3::new()),
        MqttVersion::V5 => Box::new(v5::V5::new()),
    };
    let mut link = Link {
        input: BytesMut::new(),
        out: BytesMut::new(),
    };
    dialect.connect(&options, will, &mut link.out)?;
    let (stream, keep_alive) = timeout(HANDSHAKE_PATIENCE, async {
        let mut stream = open(&address, client).await?;
        loop {
            link.flush(&mut stream).await?;
            if let Some(incoming) = dialect.read(&mut link.input, &mut link.out)? {
                match incoming {
                    Incoming::Accepted { keep_alive } => return Ok((stream, keep_alive)),
                    Incoming::Event(_) | Incoming::Quiet => {
                        return Err("The server didn't answer as an MQTT broker".to_owned());
                    }
                }
            }
            link.fill(&mut stream).await?;
        }
    })
    .await
    .map_err(|_| "The broker didn't answer in time".to_owned())??;
    for subscription in options.subscriptions {
        let command = MqttCommand::Subscribe {
            filter: subscription.filter,
            qos: subscription.qos,
        };
        dialect.send(command, &mut link.out)?;
    }
    let (events, received) = mpsc::channel(EVENT_BUFFER);
    let (commands, to_send) = mpsc::channel(COMMAND_BUFFER);
    let ping_every = Duration::from_secs(keep_alive.unwrap_or(options.keep_alive).into());
    tokio::spawn(async move {
        let reason = Session {
            stream,
            link,
            dialect,
            ping_every,
            events: events.clone(),
            to_send,
        }
        .run()
        .await
        .err();
        let _ = events.send(MqttEvent::Closed(reason)).await;
    });
    Ok((MqttHandle { commands }, received))
}

struct Link {
    input: BytesMut,
    out: BytesMut,
}

impl Link {
    async fn flush(&mut self, stream: &mut (impl AsyncWrite + Unpin)) -> Result<(), String> {
        if !self.out.is_empty() {
            stream.write_all(&self.out).await.map_err(lost)?;
            stream.flush().await.map_err(lost)?;
            self.out.clear();
        }
        Ok(())
    }

    async fn fill(&mut self, stream: &mut (impl AsyncRead + Unpin)) -> Result<(), String> {
        match stream.read_buf(&mut self.input).await.map_err(lost)? {
            0 => Err("The broker closed the connection".to_owned()),
            _ => Ok(()),
        }
    }
}

#[expect(clippy::needless_pass_by_value, reason = "it is handed to map_err")]
fn lost(e: std::io::Error) -> String {
    format!("The connection broke: {e}")
}

struct Session {
    stream: Box<dyn Stream>,
    link: Link,
    dialect: Box<dyn Dialect>,
    ping_every: Duration,
    events: mpsc::Sender<MqttEvent>,
    to_send: mpsc::Receiver<MqttCommand>,
}

impl Session {
    async fn run(mut self) -> Result<(), String> {
        let is_pinging = !self.ping_every.is_zero();
        let period = self.ping_every.max(Duration::from_secs(1));
        let mut ping = tokio::time::interval_at(Instant::now() + period, period);
        loop {
            while let Some(incoming) = self
                .dialect
                .read(&mut self.link.input, &mut self.link.out)?
            {
                if let Incoming::Event(event) = incoming
                    && self.events.send(event).await.is_err()
                {
                    return self.leave().await;
                }
            }
            self.link.flush(&mut self.stream).await?;
            tokio::select! {
                () = self.events.closed() => return self.leave().await,
                command = self.to_send.recv(), if !self.dialect.is_full() => match command {
                    Some(command) => self.dialect.send(command, &mut self.link.out)?,
                    None => return self.leave().await,
                },
                filled = self.link.fill(&mut self.stream) => filled?,
                _ = ping.tick(), if is_pinging => self.dialect.ping(&mut self.link.out)?,
            }
        }
    }

    async fn leave(mut self) -> Result<(), String> {
        self.dialect.disconnect(&mut self.link.out);
        let _ = self.link.flush(&mut self.stream).await;
        let _ = self.stream.shutdown().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_name_a_host_a_port_and_whether_it_is_encrypted() {
        let read = |typed: &str| {
            address(typed).map(|address| (address.host, address.port, address.is_encrypted))
        };
        assert_eq!(read("localhost"), Ok(("localhost".into(), 1883, false)));
        assert_eq!(read("mqtts://h/"), Ok(("h".into(), 8883, true)));
        assert_eq!(read("mqtt://[::1]:99"), Ok(("::1".into(), 99, false)));
        assert_eq!(read(" ssl://h:1 "), Ok(("h".into(), 1, true)));
        for bad in ["", "ws://h", "mqtt://", "mqtt://h:99999"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    /// A broker's bytes can be anything; a parser that panics would take the
    /// app down.
    #[test]
    fn no_bytes_from_a_broker_panic_and_every_packet_makes_progress() {
        const FIRST: [u8; 14] = [
            0x20, 0x30, 0x33, 0x35, 0x40, 0x50, 0x62, 0x70, 0x90, 0xb0, 0xd0, 0xe0, 0xf0, 0x00,
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed.to_be_bytes()
        };
        let cases = std::env::var("RUSTMAN_FUZZ_CASES")
            .ok()
            .and_then(|cases| cases.parse().ok())
            .unwrap_or(20_000);
        for case in 0..cases {
            let mut dialect: Box<dyn Dialect> = if case % 2 == 0 {
                Box::new(v3::V3::new())
            } else {
                Box::new(v5::V5::new())
            };
            let mut input = BytesMut::new();
            for _ in 0..4 {
                let [kind, length, small, bytes @ ..] = random();
                let more = random();
                let body: Vec<u8> = bytes
                    .into_iter()
                    .chain(more)
                    .map(|byte| if small % 2 == 0 { byte % 8 } else { byte })
                    .take(usize::from(length % 14))
                    .collect();
                input.extend([FIRST[usize::from(kind) % FIRST.len()]]);
                input.extend([length % 14]);
                input.extend(body);
            }
            let mut out = BytesMut::new();
            loop {
                let before = input.len();
                match dialect.read(&mut input, &mut out) {
                    Ok(Some(_)) => assert!(input.len() < before),
                    Ok(None) | Err(_) => break,
                }
            }
        }
    }
}
