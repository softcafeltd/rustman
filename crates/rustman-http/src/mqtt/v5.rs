//! MQTT 5.

use std::collections::HashMap;

use bytes::BytesMut;
use rumqttc::v5::mqttbytes::v5::{
    Connect, ConnectProperties, ConnectReturnCode, Filter, LastWill, Login, Packet, Publish,
    Subscribe, SubscribeReasonCode, Unsubscribe,
};
use rumqttc::v5::mqttbytes::{Error, QoS};
use rumqttc::v5::{MqttState, Request, StateError};
use rustman_core::domain::mqtt::{MqttOptions, Qos};

use super::session::{Dialect, Incoming, MAX_PACKET, MAX_UNANSWERED, Will};
use super::{MqttCommand, MqttEvent};

pub(super) struct V5 {
    state: MqttState,
    /// Filters of subscriptions not answered yet, by packet id.
    asked: HashMap<u16, String>,
    /// The largest packet the broker takes, when it says.
    largest: Option<u32>,
}

impl V5 {
    pub(super) fn new() -> Self {
        Self {
            state: MqttState::new(MAX_UNANSWERED, false),
            asked: HashMap::new(),
            largest: None,
        }
    }

    fn put(&mut self, request: Request, out: &mut BytesMut) -> Result<(), String> {
        let packet = self
            .state
            .handle_outgoing_packet(request)
            .map_err(|e| explain(&e))?;
        self.state.events.clear();
        self.write(packet, out)
    }

    fn write(&self, packet: Option<Packet>, out: &mut BytesMut) -> Result<(), String> {
        match packet {
            Some(packet) => packet
                .write(out, self.largest)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            None => Ok(()),
        }
    }
}

impl Dialect for V5 {
    fn connect(
        &mut self,
        options: &MqttOptions,
        will: Option<Will>,
        out: &mut BytesMut,
    ) -> Result<(), String> {
        let mut properties = ConnectProperties::new();
        properties.max_packet_size = Some(MAX_PACKET);
        // A session ends with its connection unless it is given a life of
        // its own.
        properties.session_expiry_interval = (!options.clean_session).then_some(u32::MAX);
        let connect = Connect {
            keep_alive: options.keep_alive,
            client_id: options.client_id.clone(),
            clean_start: options.clean_session,
            properties: Some(properties),
        };
        let will = will
            .map(|will| LastWill::new(will.topic, will.payload, qos(will.qos), will.retain, None));
        let login = (!options.username.is_empty() || !options.password.is_empty()).then(|| Login {
            username: options.username.clone(),
            password: options.password.clone(),
        });
        self.write(Some(Packet::Connect(connect, will, login)), out)
    }

    fn send(&mut self, command: MqttCommand, out: &mut BytesMut) -> Result<(), String> {
        let request = match command {
            MqttCommand::Publish {
                topic,
                payload,
                qos: level,
                retain,
            } => {
                let mut publish = Publish::new(topic, qos(level), payload, None);
                publish.retain = retain;
                Request::Publish(publish)
            }
            MqttCommand::Subscribe { filter, qos: level } => {
                let subscribe = Subscribe::new(Filter::new(filter.clone(), qos(level)), None);
                let packet = self
                    .state
                    .handle_outgoing_packet(Request::Subscribe(subscribe))
                    .map_err(|e| explain(&e))?;
                self.state.events.clear();
                if let Some(Packet::Subscribe(subscribe)) = &packet {
                    self.asked.insert(subscribe.pkid, filter);
                }
                return self.write(packet, out);
            }
            MqttCommand::Unsubscribe { filter } => {
                Request::Unsubscribe(Unsubscribe::new(filter, None))
            }
        };
        self.put(request, out)
    }

    fn is_full(&self) -> bool {
        self.state.collision.is_some() || self.state.inflight() + 1 >= MAX_UNANSWERED
    }

    fn ping(&mut self, out: &mut BytesMut) -> Result<(), String> {
        if self.state.await_pingresp {
            return Err("The broker stopped answering".to_owned());
        }
        self.put(Request::PingReq, out)
    }

    fn disconnect(&mut self, out: &mut BytesMut) {
        let _ = self.put(Request::Disconnect, out);
    }

    fn read(
        &mut self,
        input: &mut BytesMut,
        out: &mut BytesMut,
    ) -> Result<Option<Incoming>, String> {
        let packet = match Packet::read(input, Some(MAX_PACKET)) {
            Ok(packet) => packet,
            Err(Error::InsufficientBytes(_)) => return Ok(None),
            Err(e) => return Err(format!("The broker sent something unreadable: {e}")),
        };
        let event = match &packet {
            Packet::ConnAck(answer) if answer.code != ConnectReturnCode::Success => {
                let said = answer
                    .properties
                    .as_ref()
                    .and_then(|properties| properties.reason_string.clone())
                    .unwrap_or_else(|| words(&format!("{:?}", answer.code)));
                return Err(format!("The broker refused the connection: {said}"));
            }
            Packet::ConnAck(answer) => {
                let properties = answer.properties.as_ref();
                self.largest = properties.and_then(|properties| properties.max_packet_size);
                Incoming::Accepted {
                    keep_alive: properties.and_then(|properties| properties.server_keep_alive),
                }
            }
            Packet::Publish(publish) => Incoming::Event(MqttEvent::Message {
                topic: String::from_utf8_lossy(&publish.topic).into_owned(),
                payload: publish.payload.to_vec(),
                qos: from_qos(publish.qos),
                retain: publish.retain,
            }),
            Packet::SubAck(answer) => {
                self.asked
                    .remove(&answer.pkid)
                    .map_or(Incoming::Quiet, |filter| {
                        Incoming::Event(MqttEvent::Subscribed {
                            filter,
                            granted: answer.return_codes.first().and_then(|code| match code {
                                SubscribeReasonCode::Success(level) => Some(from_qos(*level)),
                                _ => None,
                            }),
                        })
                    })
            }
            _ => Incoming::Quiet,
        };
        let answer = self
            .state
            .handle_incoming_packet(packet)
            .map_err(|e| explain(&e))?;
        self.state.events.clear();
        self.write(answer, out)?;
        Ok(Some(event))
    }
}

fn explain(error: &StateError) -> String {
    match error {
        StateError::ServerDisconnect {
            reason_code,
            reason_string,
        } => {
            let said = reason_string
                .clone()
                .unwrap_or_else(|| words(&format!("{reason_code:?}")));
            format!("The broker ended the session: {said}")
        }
        other => other.to_string(),
    }
}

/// `NotAuthorized` as "not authorized".
fn words(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    out
}

fn qos(level: Qos) -> QoS {
    match level {
        Qos::AtMostOnce => QoS::AtMostOnce,
        Qos::AtLeastOnce => QoS::AtLeastOnce,
        Qos::ExactlyOnce => QoS::ExactlyOnce,
    }
}

fn from_qos(level: QoS) -> Qos {
    match level {
        QoS::AtMostOnce => Qos::AtMostOnce,
        QoS::AtLeastOnce => Qos::AtLeastOnce,
        QoS::ExactlyOnce => Qos::ExactlyOnce,
    }
}
