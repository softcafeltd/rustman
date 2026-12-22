//! Calls that stream their messages, in one direction or in both.

use std::collections::VecDeque;
use std::error::Error as _;
use std::time::{Duration, Instant};

use prost_reflect::{MessageDescriptor, MethodDescriptor};
use rustman_core::sse::SseEvent;
use rustman_core::time::now_millis;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;
use tokio::time::timeout;
use tonic::metadata::MetadataMap;
use tonic::transport::Channel;
use tonic::{Code, Status};

use super::client::{Bytes, Ended, decode, encode, expired, explain, open};
use crate::error::SendError;
use crate::events::{EventSink, MAX_EVENTS, ReceivedEvent, StreamUpdate};

/// Messages that may wait for the server to read them.
const UNSENT: usize = 16;

/// Sends messages on a call that is open. Dropping it ends the stream.
#[derive(Debug, Clone)]
pub struct Outbox {
    messages: mpsc::Sender<Bytes>,
    input: MessageDescriptor,
}

impl Outbox {
    /// Sends a message typed as JSON.
    pub fn send(&self, typed: &str) -> Result<(), String> {
        let message = encode(self.input.clone(), typed).map_err(|e| e.to_string())?;
        self.messages.try_send(message).map_err(|e| {
            let reason = match e {
                TrySendError::Full(_) => "The server hasn't read the earlier messages yet.",
                TrySendError::Closed(_) => "The call has ended.",
            };
            reason.to_owned()
        })
    }
}

impl PartialEq for Outbox {
    fn eq(&self, other: &Self) -> bool {
        self.messages.same_channel(&other.messages)
    }
}

impl Eq for Outbox {}

pub(super) struct Call<'a> {
    pub channel: &'a Channel,
    pub metadata: &'a MetadataMap,
    pub path: &'a str,
    pub method: &'a MethodDescriptor,
    pub typed: &'a str,
    pub deadline: Instant,
    pub body_limit: usize,
}

/// The newest replies of a call, at most [`MAX_EVENTS`] and as many bytes as
/// a body may have.
#[derive(Default)]
pub(super) struct Replies {
    kept: VecDeque<(Value, usize)>,
    size: usize,
    pub wire: usize,
    pub were_dropped: bool,
}

impl Replies {
    fn add(&mut self, reply: Value, size: usize, limit: usize) {
        self.size += size;
        self.kept.push_back((reply, size));
        while self.kept.len() > MAX_EVENTS || (self.size > limit && self.kept.len() > 1) {
            let Some((_, size)) = self.kept.pop_front() else {
                break;
            };
            self.size -= size;
            self.were_dropped = true;
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// All of them as a JSON list, or the only one a method answers with.
    pub(super) fn into_json(self, is_list: bool) -> Value {
        let mut replies = self.kept.into_iter().map(|(reply, _)| reply);
        if is_list {
            replies.collect()
        } else {
            replies.next().unwrap_or_default()
        }
    }
}

/// Makes the call. With a `sink` it lasts until the server or the user ends
/// it, and the messages of a method that takes a stream come from the
/// [`Outbox`]. Without one, nobody is there to type: the typed message is
/// the only one, and the call has until its deadline.
pub(super) async fn exchange(
    call: &Call<'_>,
    sink: Option<&EventSink>,
) -> Result<(Ended, Replies), SendError> {
    let (messages, to_send) = mpsc::channel(UNSENT);
    let input = call.method.input();
    let outbox = if sink.is_some() && call.method.is_client_streaming() {
        Some(Outbox { messages, input })
    } else {
        let _ = messages.send(encode(input, call.typed)?).await;
        drop(messages);
        None
    };
    let started = Instant::now();
    let left = call.deadline.saturating_duration_since(started);
    let mut ended = Ended {
        headers: MetadataMap::new(),
        message: None,
        trailers: MetadataMap::new(),
        status: Status::cancelled("Stopped."),
        first_byte: Duration::ZERO,
    };
    let mut replies = Replies::default();
    let read = if let Some(sink) = sink {
        let _ = sink.updates.send(StreamUpdate::Calling { outbox }).await;
        let reading = read(call, to_send, None, Some(sink), &mut ended, &mut replies);
        tokio::select! {
            biased;
            () = sink.stop.cancelled() => return Ok((ended, replies)),
            read = reading => read,
        }
    } else {
        let reading = read(call, to_send, Some(left), None, &mut ended, &mut replies);
        match timeout(left, reading).await {
            Ok(Ok(status)) if status.code() == Code::Cancelled && started.elapsed() >= left => {
                Ok(expired(left).status)
            }
            Ok(read) => read,
            Err(_) => Ok(expired(left).status),
        }
    };
    ended.status = read.map_err(|status| SendError::GrpcConnection(explain(&status)))?;
    if ended.status.code() == Code::Ok && !call.method.is_server_streaming() && replies.is_empty() {
        ended.status = Status::internal("The server sent no reply.");
    }
    if let Some(sink) = sink
        && ended.status.code() != Code::Ok
    {
        let reason = explain(&ended.status);
        let _ = sink.updates.send(StreamUpdate::Broken(reason)).await;
    }
    Ok((ended, replies))
}

/// Reads until the server ends the call and returns the status it ended
/// with. An error is a connection that failed before the server answered.
async fn read(
    call: &Call<'_>,
    to_send: mpsc::Receiver<Bytes>,
    limit: Option<Duration>,
    sink: Option<&EventSink>,
    ended: &mut Ended,
    replies: &mut Replies,
) -> Result<Status, Status> {
    let started = Instant::now();
    let opened = open(
        call.channel,
        call.metadata,
        call.path,
        to_send,
        limit,
        call.body_limit,
    )
    .await;
    ended.first_byte = started.elapsed();
    let response = match opened {
        Ok(response) => response,
        Err(status) if status.source().is_some() => return Err(status),
        Err(status) => {
            ended.headers = status.metadata().clone();
            return Ok(status);
        }
    };
    let (headers, mut stream, _) = response.into_parts();
    ended.headers = headers;
    loop {
        let message = match stream.message().await {
            Ok(Some(message)) => message,
            Ok(None) => {
                ended.trailers = stream.trailers().await?.unwrap_or_default();
                return Ok(Status::ok(""));
            }
            Err(status) => {
                ended.trailers = status.metadata().clone();
                return Ok(status);
            }
        };
        replies.wire += message.len();
        let reply = match decode(call.method.output(), &message) {
            Ok(reply) => reply,
            Err(e) => return Ok(Status::internal(e.to_string())),
        };
        let text = reply.to_string();
        replies.add(reply, text.len(), call.body_limit);
        if let Some(sink) = sink {
            let received = ReceivedEvent {
                at_ms: now_millis(),
                event: SseEvent {
                    data: text,
                    ..SseEvent::default()
                },
            };
            let _ = sink
                .updates
                .send(StreamUpdate::Events(vec![received]))
                .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_replies_are_kept() {
        let mut replies = Replies::default();
        for n in 0..=MAX_EVENTS {
            replies.add(n.into(), 1, 1_000_000);
        }
        assert!(replies.were_dropped);
        let all = replies.into_json(true);
        assert_eq!(
            (&all[0], all.as_array().unwrap().len()),
            (&1.into(), MAX_EVENTS)
        );

        let mut replies = Replies::default();
        for text in ["aaaa", "bbbb", "cccc"] {
            replies.add(text.into(), 4, 9);
        }
        assert_eq!(replies.into_json(true), serde_json::json!(["bbbb", "cccc"]));
        assert_eq!(Replies::default().into_json(false), Value::Null);
    }
}
