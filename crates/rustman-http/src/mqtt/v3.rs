//! MQTT 3.1.1.

use std::collections::HashMap;

use bytes::BytesMut;
use rumqttc::mqttbytes::Error;
use rumqttc::{
    Connect, ConnectReturnCode, Disconnect, LastWill, Login, MqttState, Packet, PingReq, Publish,
    QoS, Request, Subscribe, SubscribeReasonCode, Unsubscribe,
};
use rustman_core::domain::mqtt::{MqttOptions, Qos};

use super::session::{Dialect, Incoming, MAX_PACKET, MAX_UNANSWERED, Will};
use super::{MqttCommand, MqttEvent};

pub(super) struct V3 {
    state: MqttState,
    /// Filters of subscriptions not answered yet, by packet id.
    asked: HashMap<u16, String>,
}

impl V3 {
    pub(super) fn new() -> Self {
        Self {
            state: MqttState::new(MAX_UNANSWERED, false),
            asked: HashMap::new(),
        }
    }

    fn put(&mut self, request: Request, out: &mut BytesMut) -> Result<(), String> {
        let packet = self
            .state
            .handle_outgoing_packet(request)
            .map_err(|e| e.to_string())?;
        self.state.events.clear();
        write(packet, out)
    }
}

impl Dialect for V3 {
    fn connect(
        &mut self,
        options: &MqttOptions,
        will: Option<Will>,
        out: &mut BytesMut,
    ) -> Result<(), String> {
        let mut connect = Connect::new(options.client_id.as_str());
        connect.keep_alive = options.keep_alive;
        connect.clean_session = options.clean_session;
        connect.last_will =
            will.map(|will| LastWill::new(will.topic, will.payload, qos(will.qos), will.retain));
        if !options.username.is_empty() || !options.password.is_empty() {
            connect.login = Some(Login {
                username: options.username.clone(),
                password: options.password.clone(),
            });
        }
        write(Some(Packet::Connect(connect)), out)
    }

    fn send(&mut self, command: MqttCommand, out: &mut BytesMut) -> Result<(), String> {
        let request = match command {
            MqttCommand::Publish {
                topic,
                payload,
                qos: level,
                retain,
            } => {
                let mut publish = Publish::new(topic, qos(level), payload);
                publish.retain = retain;
                Request::Publish(publish)
            }
            MqttCommand::Subscribe { filter, qos: level } => {
                let subscribe = Subscribe::new(filter.clone(), qos(level));
                let packet = self
                    .state
                    .handle_outgoing_packet(Request::Subscribe(subscribe))
                    .map_err(|e| e.to_string())?;
                self.state.events.clear();
                if let Some(Packet::Subscribe(subscribe)) = &packet {
                    self.asked.insert(subscribe.pkid, filter);
                }
                return write(packet, out);
            }
            MqttCommand::Unsubscribe { filter } => Request::Unsubscribe(Unsubscribe::new(filter)),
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
        self.put(Request::PingReq(PingReq), out)
    }

    fn disconnect(&mut self, out: &mut BytesMut) {
        let _ = self.put(Request::Disconnect(Disconnect), out);
    }

    fn read(
        &mut self,
        input: &mut BytesMut,
        out: &mut BytesMut,
    ) -> Result<Option<Incoming>, String> {
        let packet = match Packet::read(input, MAX_PACKET as usize) {
            Ok(packet) => packet,
            Err(Error::InsufficientBytes(_)) => return Ok(None),
            Err(e) => return Err(format!("The broker sent something unreadable: {e}")),
        };
        if let Packet::ConnAck(answer) = &packet {
            return match refusal(answer.code) {
                None => Ok(Some(Incoming::Accepted { keep_alive: None })),
                Some(reason) => Err(format!("The broker refused the connection: {reason}")),
            };
        }
        let event = match &packet {
            Packet::Publish(publish) => Some(MqttEvent::Message {
                topic: publish.topic.clone(),
                payload: publish.payload.to_vec(),
                qos: from_qos(publish.qos),
                retain: publish.retain,
            }),
            Packet::SubAck(answer) => {
                self.asked
                    .remove(&answer.pkid)
                    .map(|filter| MqttEvent::Subscribed {
                        filter,
                        granted: answer.return_codes.first().and_then(|code| match code {
                            SubscribeReasonCode::Success(level) => Some(from_qos(*level)),
                            SubscribeReasonCode::Failure => None,
                        }),
                    })
            }
            _ => None,
        };
        let answer = self
            .state
            .handle_incoming_packet(packet)
            .map_err(|e| e.to_string())?;
        self.state.events.clear();
        write(answer, out)?;
        Ok(Some(event.map_or(Incoming::Quiet, Incoming::Event)))
    }
}

fn write(packet: Option<Packet>, out: &mut BytesMut) -> Result<(), String> {
    match packet {
        Some(packet) => packet
            .write(out, usize::MAX)
            .map(|_| ())
            .map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

fn refusal(code: ConnectReturnCode) -> Option<&'static str> {
    match code {
        ConnectReturnCode::Success => None,
        ConnectReturnCode::RefusedProtocolVersion => Some("it doesn't speak MQTT 3.1.1"),
        ConnectReturnCode::BadClientId => Some("the client id isn't allowed"),
        ConnectReturnCode::ServiceUnavailable => Some("it isn't available"),
        ConnectReturnCode::BadUserNamePassword => Some("the user name or password is wrong"),
        ConnectReturnCode::NotAuthorized => Some("not authorized"),
    }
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
