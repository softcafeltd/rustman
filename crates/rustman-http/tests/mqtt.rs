//! MQTT sessions against a broker that speaks raw bytes, for both protocol
//! versions.
#![cfg(feature = "mqtt")]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustman_core::domain::mqtt::{MqttMessage, MqttOptions, MqttSubscription, MqttVersion, Qos};
use rustman_http::mqtt::{MqttCommand, MqttEvent, MqttHandle, connect};
use rustman_http::{ClientOptions, TlsOptions};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc::Receiver;
use tokio::time::timeout;

const PATIENCE: Duration = Duration::from_secs(10);

type Session = (MqttHandle, Receiver<MqttEvent>);

trait Socket: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Socket for T {}

/// The broker's end of one connection.
struct Broker {
    socket: Box<dyn Socket>,
    version: MqttVersion,
}

impl Broker {
    /// The next packet's first byte, and what follows its length.
    async fn hear(&mut self) -> (u8, Vec<u8>) {
        timeout(PATIENCE, async {
            let first = self.socket.read_u8().await.unwrap();
            let (mut length, mut shift) = (0_usize, 0);
            loop {
                let byte = self.socket.read_u8().await.unwrap();
                length |= usize::from(byte & 0x7f) << shift;
                shift += 7;
                if byte & 0x80 == 0 {
                    break;
                }
            }
            let mut body = vec![0; length];
            self.socket.read_exact(&mut body).await.unwrap();
            (first, body)
        })
        .await
        .unwrap()
    }

    async fn say(&mut self, first: u8, body: &[u8]) {
        let mut packet = vec![first, u8::try_from(body.len()).unwrap()];
        packet.extend(body);
        self.socket.write_all(&packet).await.unwrap();
        self.socket.flush().await.unwrap();
    }

    /// The empty list of properties MQTT 5 puts into most packets.
    fn properties(&self) -> &'static [u8] {
        match self.version {
            MqttVersion::V3 => &[],
            MqttVersion::V5 => &[0],
        }
    }

    /// Answers the connection packet and returns it.
    async fn accept(&mut self) -> Vec<u8> {
        let (first, asked) = self.hear().await;
        assert_eq!(first, 0x10);
        let answer = [&[0, 0], self.properties()].concat();
        self.say(0x20, &answer).await;
        asked
    }
}

async fn listen() -> (String, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (format!("localhost:{port}"), listener)
}

/// Opens a session with `options`; also returns what the broker was asked.
async fn session(options: MqttOptions) -> (Session, Broker, Vec<u8>) {
    let (address, listener) = listen().await;
    let version = options.version;
    let client = ClientOptions::default();
    let (session, (broker, asked)) = tokio::join!(connect(&address, options, &client), async {
        let (socket, _) = listener.accept().await.unwrap();
        let mut broker = Broker {
            socket: Box::new(socket),
            version,
        };
        let asked = broker.accept().await;
        (broker, asked)
    });
    (session.unwrap(), broker, asked)
}

async fn next(events: &mut Receiver<MqttEvent>) -> MqttEvent {
    timeout(PATIENCE, events.recv()).await.unwrap().unwrap()
}

fn text(text: &str) -> Vec<u8> {
    let length = u16::try_from(text.len()).unwrap();
    [&length.to_be_bytes(), text.as_bytes()].concat()
}

fn holds(packet: &[u8], part: &[u8]) -> bool {
    packet.windows(part.len()).any(|window| window == part)
}

fn full_options(version: MqttVersion) -> MqttOptions {
    MqttOptions {
        version,
        client_id: "tester".into(),
        username: "ada".into(),
        password: "pw".into(),
        will: Some(MqttMessage {
            topic: "gone".into(),
            payload: "bye".into(),
            ..MqttMessage::default()
        }),
        subscriptions: vec![
            MqttSubscription {
                filter: "off".into(),
                ..MqttSubscription::default()
            },
            MqttSubscription {
                filter: "sensors/+".into(),
                qos: Qos::AtLeastOnce,
                enabled: true,
            },
        ],
        ..MqttOptions::default()
    }
}

#[tokio::test]
async fn a_session_subscribes_receives_and_publishes() {
    for version in MqttVersion::ALL {
        let ((handle, mut events), mut broker, asked) = session(full_options(version)).await;
        for part in ["tester", "ada", "pw", "gone", "bye"] {
            assert!(holds(&asked, &text(part)), "{version}: {part}");
        }

        let (first, asked) = broker.hear().await;
        assert_eq!(first, 0x82);
        assert!(holds(&asked, &text("sensors/+")) && !holds(&asked, b"off"));
        let granted = [&asked[..2], broker.properties(), &[1]].concat();
        broker.say(0x90, &granted).await;
        assert_eq!(
            next(&mut events).await,
            MqttEvent::Subscribed {
                filter: "sensors/+".into(),
                granted: Some(Qos::AtLeastOnce),
            }
        );

        let topic = text("sensors/ü");
        let message = [&topic[..], &[0, 9], broker.properties(), &[1, 255]].concat();
        broker.say(0x33, &message).await;
        assert_eq!(
            next(&mut events).await,
            MqttEvent::Message {
                topic: "sensors/ü".into(),
                payload: vec![1, 255],
                qos: Qos::AtLeastOnce,
                retain: true,
            }
        );
        let (first, acknowledged) = broker.hear().await;
        assert_eq!((first, &acknowledged[..2]), (0x40, &[0, 9][..]));

        let command = MqttCommand::Publish {
            topic: "out".into(),
            payload: b"hi".to_vec(),
            qos: Qos::ExactlyOnce,
            retain: false,
        };
        assert!(handle.send(command).await);
        let (first, published) = broker.hear().await;
        assert_eq!(first, 0x34);
        assert!(published.starts_with(&text("out")) && published.ends_with(b"hi"));
        let id = published[5..7].to_vec();
        broker.say(0x50, &id).await;
        let (first, released) = broker.hear().await;
        assert_eq!((first, &released[..2]), (0x62, &id[..]));
        broker.say(0x70, &id).await;

        let command = MqttCommand::Unsubscribe {
            filter: "sensors/+".into(),
        };
        assert!(handle.send(command).await);
        assert_eq!(broker.hear().await.0, 0xa2);

        drop(handle);
        assert_eq!(broker.hear().await.0, 0xe0, "{version} says goodbye");
        assert_eq!(next(&mut events).await, MqttEvent::Closed(None));
    }
}

#[tokio::test]
async fn a_refused_connection_and_a_refused_subscription_say_so() {
    let cases: [(MqttVersion, &[u8]); 2] =
        [(MqttVersion::V3, &[0, 5]), (MqttVersion::V5, &[0, 0x87, 0])];
    for (version, answer) in cases {
        let (address, listener) = listen().await;
        let options = MqttOptions {
            version,
            ..MqttOptions::default()
        };
        let client = ClientOptions::default();
        let (refused, ()) = tokio::join!(connect(&address, options, &client), async {
            let (socket, _) = listener.accept().await.unwrap();
            let mut broker = Broker {
                socket: Box::new(socket),
                version,
            };
            broker.hear().await;
            broker.say(0x20, answer).await;
        });
        let error = refused.unwrap_err();
        assert!(error.ends_with("not authorized"), "{version}: {error}");

        let ((_handle, mut events), mut broker, _) = session(full_options(version)).await;
        let (_, asked) = broker.hear().await;
        let refusal = [&asked[..2], broker.properties(), &[0x80]].concat();
        broker.say(0x90, &refusal).await;
        assert!(matches!(
            next(&mut events).await,
            MqttEvent::Subscribed { granted: None, .. }
        ));
    }
}

#[tokio::test]
async fn a_broker_that_ignores_pings_ends_the_session() {
    for version in MqttVersion::ALL {
        let options = MqttOptions {
            version,
            keep_alive: 1,
            ..MqttOptions::default()
        };
        let ((_handle, mut events), mut broker, _) = session(options).await;
        assert_eq!(broker.hear().await.0, 0xc0);
        broker.say(0xd0, &[]).await;
        assert_eq!(broker.hear().await.0, 0xc0);
        let closed = next(&mut events).await;
        assert!(
            matches!(&closed, MqttEvent::Closed(Some(why)) if why.contains("stopped answering")),
            "{closed:?}"
        );
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tls")
        .join(name)
}

fn server_config() -> ServerConfig {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let chain = CertificateDer::pem_file_iter(fixture("server.pem"))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let key = PrivateKeyDer::from_pem_file(fixture("server.key")).unwrap();
    ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap()
}

#[tokio::test]
async fn an_encrypted_session_needs_a_trusted_certificate() {
    let with_ca = ClientOptions {
        ca_pem: Some(fixture("ca.pem")),
        ..ClientOptions::default()
    };
    let accept_any = ClientOptions {
        tls: TlsOptions {
            accept_invalid_certs: true,
            ..TlsOptions::default()
        },
        ..ClientOptions::default()
    };
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_config()));
    for (client, is_trusted) in [
        (ClientOptions::default(), false),
        (with_ca, true),
        (accept_any, true),
    ] {
        let (address, listener) = listen().await;
        let address = format!("mqtts://{address}");
        let (opened, _broker) =
            tokio::join!(connect(&address, MqttOptions::default(), &client), async {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut broker = Broker {
                    socket: Box::new(acceptor.accept(tcp).await.ok()?),
                    version: MqttVersion::V3,
                };
                broker.accept().await;
                Some(broker)
            });
        assert_eq!(opened.is_ok(), is_trusted, "{:?}", opened.err());
    }
}
