use std::collections::HashMap;
use std::error::Error as _;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::{Buf, BufMut};
use http::uri::PathAndQuery;
use hyper_util::rt::TokioIo;
use prost::Message as _;
use prost_reflect::{DynamicMessage, MessageDescriptor};
use reqwest::header::{CONTENT_TYPE, HeaderMap};
use rustman_core::domain::grpc::{GrpcOptions, GrpcSource, GrpcStatus, code_name, http_equivalent};
use rustman_core::domain::headers::Headers;
use rustman_core::domain::model::Auth;
use rustman_core::domain::request::ApiKeyLocation;
use rustman_core::domain::resolved::ResolvedRequest;
use rustman_core::domain::response::{SentHeader, SentRequest, Timings};
use rustman_core::run::{BodySize, Response, SendOptions};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tonic::client::Grpc;
use tonic::codec::{Codec, DecodeBuf, Decoder, EncodeBuf, Encoder};
use tonic::metadata::MetadataMap;
use tonic::transport::{Channel, Endpoint};
use tonic::{Code, Request, Status, Streaming};

use super::schema::{Schema, path_of};
use super::stream::{self, Call};
use super::{GrpcMethod, details, reflection};
use crate::client::ClientOptions;
use crate::connect::{self, Address, Schemes};
use crate::error::SendError;
use crate::events::EventSink;
use crate::request::header_rows;
use crate::transport::{SENT_BODY_PREVIEW, is_credential, micros};

const SCHEMES: Schemes = Schemes {
    name: "gRPC",
    plain: &["http", "grpc"],
    encrypted: &["https", "grpcs"],
    plain_port: 80,
    encrypted_port: 443,
};

/// Calls gRPC methods. Clones share their connections and the descriptions
/// of the servers they called.
#[derive(Debug, Clone)]
pub struct GrpcClient {
    shared: Arc<Shared>,
}

#[derive(Debug)]
struct Shared {
    options: ClientOptions,
    channels: Mutex<HashMap<String, Channel>>,
    schemas: Mutex<HashMap<SchemaKey, Schema>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SchemaKey {
    Server(String),
    Files(Vec<String>, Vec<String>),
}

/// How a call ended, once the server was reached.
pub(super) struct Ended {
    pub headers: MetadataMap,
    pub message: Option<Bytes>,
    pub trailers: MetadataMap,
    pub status: Status,
    pub first_byte: Duration,
}

impl GrpcClient {
    pub fn new(options: ClientOptions) -> Self {
        Self {
            shared: Arc::new(Shared {
                options,
                channels: Mutex::default(),
                schemas: Mutex::default(),
            }),
        }
    }

    /// The methods `request`'s server or files describe, read anew.
    pub async fn methods(
        &self,
        request: &ResolvedRequest<'_>,
        options: &SendOptions,
    ) -> Result<Vec<GrpcMethod>, String> {
        let grpc = settings(request).map_err(|e| e.to_string())?;
        if grpc.source == GrpcSource::Files {
            let schema = self.schema_of_files(grpc).await;
            return schema
                .map(|schema| schema.methods())
                .map_err(|e| e.to_string());
        }
        let described = async {
            let address = address(request)?;
            let key = SchemaKey::Server(origin(&address));
            lock(&self.shared.schemas).remove(&key);
            let channel = self.channel(&address).await?;
            self.schema_of_server(&address, &channel, &metadata(request)?)
                .await
        };
        within(options.timeout, described)
            .await
            .map(|schema| schema.methods())
            .map_err(|e| e.to_string())
    }

    pub(crate) async fn call(
        &self,
        request: &ResolvedRequest<'_>,
        options: &SendOptions,
        sink: Option<&EventSink>,
        sent: &mut Option<SentRequest>,
    ) -> Result<Response, SendError> {
        let started = Instant::now();
        let deadline = started + options.timeout;
        let grpc = settings(request)?;
        let address = address(request)?;
        let metadata = metadata(request)?;
        let typed = request.body.sent_text();
        let (channel, connected, method, schema) = within(options.timeout, async {
            let from_files = match grpc.source {
                GrpcSource::Files => Some(self.schema_of_files(grpc).await?),
                GrpcSource::Reflection => None,
            };
            let connecting = Instant::now();
            let is_open = lock(&self.shared.channels).contains_key(&origin(&address));
            let channel = self.channel(&address).await?;
            let connected = (!is_open).then(|| connecting.elapsed());
            let schema = match from_files {
                Some(schema) => schema,
                None => self.schema_of_server(&address, &channel, &metadata).await?,
            };
            let method = schema.method(&grpc.method).map_err(SendError::Grpc)?;
            Ok((channel, connected, method, schema))
        })
        .await?;
        let path = format!("/{}", path_of(&method));
        let streams = method.is_client_streaming() || method.is_server_streaming();
        let message = if streams {
            None
        } else {
            Some(encode(method.input(), &typed)?)
        };
        *sent = Some(snapshot(request, &address, &path, &metadata));

        let called = Instant::now();
        let is_stream = method.is_server_streaming();
        let mut truncated = false;
        let (ended, wire, body) = if let Some(message) = message {
            let left = deadline.saturating_duration_since(called);
            let mut ended = one_reply(&channel, &metadata, &path, message, left, options).await?;
            let reply = ended
                .message
                .take()
                .filter(|_| ended.status.code() == Code::Ok);
            let wire = reply.as_ref().map_or(0, Vec::len);
            let body =
                reply.map(|reply| decode(method.output(), &reply).map(|reply| pretty(&reply)));
            (ended, wire, body.transpose()?)
        } else {
            let call = Call {
                channel: &channel,
                metadata: &metadata,
                path: &path,
                method: &method,
                typed: &typed,
                deadline,
                body_limit: options.body_limit,
            };
            let (ended, replies) = stream::exchange(&call, sink).await?;
            truncated = replies.were_dropped;
            let is_answered = !replies.is_empty() || ended.status.code() == Code::Ok;
            let wire = replies.wire;
            let body = is_answered.then(|| pretty(&replies.into_json(is_stream)));
            (ended, wire, body)
        };
        let took = called.elapsed();
        let code = code_of(&ended.status);
        let body = body.unwrap_or_else(|| details::body(&ended.status, code, &schema.pool));
        Ok(Response {
            status: http_equivalent(code),
            reason: code_name(code).to_owned(),
            headers: rows(ended.headers),
            size: BodySize {
                wire,
                decoded: body.len(),
            },
            body,
            truncated,
            redirects: Vec::new(),
            sent: None,
            attempts: 1,
            timings: Some(Timings {
                dns_us: None,
                connect_us: connected.map(micros),
                ttfb_us: micros(ended.first_byte),
                download_us: micros(took.saturating_sub(ended.first_byte)),
            }),
            grpc: Some(GrpcStatus {
                code,
                is_stream,
                trailers: rows(ended.trailers).into_iter().collect(),
            }),
        })
    }

    /// The open connection to `address`, or a new one.
    async fn channel(&self, address: &Address) -> Result<Channel, SendError> {
        let origin = origin(address);
        let open = lock(&self.shared.channels).get(&origin).cloned();
        if let Some(channel) = open {
            return Ok(channel);
        }
        let shared = self.shared.clone();
        let to = address.clone();
        // It is asked again whenever the connection was lost.
        let connector = tower::service_fn(move |_| {
            let (shared, to) = (shared.clone(), to.clone());
            async move {
                connect::open(&to, &shared.options, &[b"h2"])
                    .await
                    .map(TokioIo::new)
                    .map_err(std::io::Error::other)
            }
        });
        let channel = Endpoint::from_shared(origin.clone())
            .map_err(|e| SendError::Grpc(e.to_string()))?
            .connect_with_connector(connector)
            .await
            .map_err(|e| SendError::GrpcConnection(root(&e)))?;
        lock(&self.shared.channels).insert(origin, channel.clone());
        Ok(channel)
    }

    async fn schema_of_server(
        &self,
        address: &Address,
        channel: &Channel,
        metadata: &MetadataMap,
    ) -> Result<Schema, SendError> {
        let key = SchemaKey::Server(origin(address));
        let known = lock(&self.shared.schemas).get(&key).cloned();
        if let Some(schema) = known {
            return Ok(schema);
        }
        let schema = reflection::describe(channel, metadata)
            .await
            .map_err(SendError::Grpc)?;
        lock(&self.shared.schemas).insert(key, schema.clone());
        Ok(schema)
    }

    async fn schema_of_files(&self, grpc: &GrpcOptions) -> Result<Schema, SendError> {
        let key = SchemaKey::Files(grpc.files.clone(), grpc.import_paths.clone());
        let known = lock(&self.shared.schemas).get(&key).cloned();
        let (files, import_paths) = (grpc.files.clone(), grpc.import_paths.clone());
        let schema = tokio::task::spawn_blocking(move || match known {
            Some(schema) if schema.is_fresh() => Ok(schema),
            _ => Schema::read(&files, &import_paths),
        })
        .await
        .map_err(|e| SendError::Grpc(e.to_string()))?
        .map_err(SendError::Grpc)?;
        lock(&self.shared.schemas).insert(key, schema.clone());
        Ok(schema)
    }
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn settings<'a>(request: &'a ResolvedRequest<'_>) -> Result<&'a GrpcOptions, SendError> {
    let missing = || SendError::Grpc("This isn't a gRPC request.".to_owned());
    request.grpc.as_ref().ok_or_else(missing)
}

fn address(request: &ResolvedRequest<'_>) -> Result<Address, SendError> {
    SCHEMES.read(&request.url).map_err(SendError::Grpc)
}

fn origin(address: &Address) -> String {
    let scheme = if address.is_encrypted {
        "https"
    } else {
        "http"
    };
    format!("{scheme}://{address}")
}

async fn within<T>(
    limit: Duration,
    work: impl Future<Output = Result<T, SendError>>,
) -> Result<T, SendError> {
    timeout(limit, work)
        .await
        .unwrap_or(Err(SendError::TimedOut))
}

/// The header rows and the auth of `request`, sent as metadata.
fn metadata(request: &ResolvedRequest<'_>) -> Result<MetadataMap, SendError> {
    let unusable = match &request.auth {
        Auth::Digest { .. } => Some("Digest auth"),
        Auth::AwsSigV4 { .. } => Some("AWS Signature"),
        Auth::ApiKey {
            location: ApiKeyLocation::Query,
            ..
        } => Some("An API key in the query"),
        _ => None,
    };
    if let Some(auth) = unusable {
        return Err(SendError::Grpc(format!("{auth} can't be used with gRPC.")));
    }
    let mut rows = header_rows(request.headers.clone(), request.auth.clone())?;
    rows.remove(CONTENT_TYPE);
    Ok(MetadataMap::from_headers(rows))
}

fn rows(metadata: MetadataMap) -> Headers {
    let headers: HeaderMap = metadata.into_headers();
    headers
        .iter()
        .map(|(name, value)| {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            (name.as_str().to_owned(), value)
        })
        .collect()
}

pub(super) fn encode(input: MessageDescriptor, typed: &str) -> Result<Bytes, SendError> {
    let typed = if typed.trim().is_empty() { "{}" } else { typed };
    let mut json = serde_json::Deserializer::from_str(typed);
    let name = input.full_name().to_owned();
    DynamicMessage::deserialize(input, &mut json)
        .and_then(|message| json.end().map(|()| message.encode_to_vec()))
        .map_err(|e| SendError::Grpc(format!("The message isn't a valid {name}: {e}")))
}

pub(super) fn decode(output: MessageDescriptor, message: &[u8]) -> Result<Value, SendError> {
    let name = output.full_name().to_owned();
    let unreadable =
        |e: &dyn std::fmt::Display| SendError::Grpc(format!("The reply isn't a valid {name}: {e}"));
    let message = DynamicMessage::decode(output, message).map_err(|e| unreadable(&e))?;
    details::to_json(&message).map_err(|e| unreadable(&e))
}

fn pretty(json: &Value) -> Vec<u8> {
    format!("{json:#}").into_bytes()
}

fn snapshot(
    request: &ResolvedRequest<'_>,
    address: &Address,
    path: &str,
    metadata: &MetadataMap,
) -> SentRequest {
    let api_key = match &request.auth {
        Auth::ApiKey { name, .. } => Some(name.as_str()),
        _ => None,
    };
    SentRequest {
        method: "POST".to_owned(),
        url: format!("{}{path}", origin(address)),
        headers: rows(metadata.clone())
            .into_iter()
            .map(|(name, value)| SentHeader {
                secret: is_credential(&name, api_key),
                name,
                value,
            })
            .collect(),
        body: request.body.sent_summary(SENT_BODY_PREVIEW),
    }
}

/// [`unary`], given up after `left`.
async fn one_reply(
    channel: &Channel,
    metadata: &MetadataMap,
    path: &str,
    message: Bytes,
    left: Duration,
    options: &SendOptions,
) -> Result<Ended, SendError> {
    let called = Instant::now();
    let made = unary(channel, metadata, path, message, left, options);
    let made = timeout(left, made).await;
    let is_late = called.elapsed() >= left;
    match made {
        // The limit is also in the request, so the channel may be first to
        // give up, which it calls cancelled.
        Ok(Ok(ended)) if ended.status.code() != Code::Cancelled || !is_late => Ok(ended),
        Ok(Err(status)) if !is_late => Err(SendError::GrpcConnection(explain(&status))),
        _ => Ok(expired(called.elapsed())),
    }
}

/// Sends one message and reads one. An error is a connection that failed;
/// a status from the server is an ending like any other.
async fn unary(
    channel: &Channel,
    metadata: &MetadataMap,
    path: &str,
    message: Bytes,
    left: Duration,
    options: &SendOptions,
) -> Result<Ended, Status> {
    let started = Instant::now();
    let (messages, to_send) = mpsc::channel(1);
    let _ = messages.send(message).await;
    drop(messages);
    let opened = open(
        channel,
        metadata,
        path,
        to_send,
        Some(left),
        options.body_limit,
    )
    .await;
    let first_byte = started.elapsed();
    let ended = |headers, message, trailers, status| Ended {
        headers,
        message,
        trailers,
        status,
        first_byte,
    };
    let response = match opened {
        Ok(response) => response,
        Err(status) if status.source().is_some() => return Err(status),
        Err(status) => {
            return Ok(ended(
                status.metadata().clone(),
                None,
                MetadataMap::new(),
                status,
            ));
        }
    };
    let (headers, mut replies, _) = response.into_parts();
    let read = async {
        let message = replies.message().await?;
        let trailers = replies.trailers().await?.unwrap_or_default();
        Ok::<_, Status>((message, trailers))
    };
    match read.await {
        Ok((None, trailers)) => {
            let status = Status::internal("The server sent no reply.");
            Ok(ended(headers, None, trailers, status))
        }
        Ok((message, trailers)) => Ok(ended(headers, message, trailers, Status::ok(""))),
        Err(status) if status.source().is_some() => Err(status),
        Err(status) => Ok(ended(headers, None, status.metadata().clone(), status)),
    }
}

pub(super) fn expired(waited: Duration) -> Ended {
    Ended {
        headers: MetadataMap::new(),
        message: None,
        trailers: MetadataMap::new(),
        status: Status::deadline_exceeded("The server didn't answer before the timeout."),
        first_byte: waited,
    }
}

fn code_of(status: &Status) -> u16 {
    u16::try_from(i32::from(status.code())).unwrap_or_default()
}

/// Opens `path`, `/package.Service/Method`, and sends whatever `messages` yields until its sender is
/// dropped.
pub(super) async fn open(
    channel: &Channel,
    metadata: &MetadataMap,
    path: &str,
    messages: mpsc::Receiver<Bytes>,
    limit: Option<Duration>,
    largest_reply: usize,
) -> Result<tonic::Response<Streaming<Bytes>>, Status> {
    let path = PathAndQuery::try_from(path).map_err(|e| Status::internal(e.to_string()))?;
    let mut grpc = Grpc::new(channel.clone()).max_decoding_message_size(largest_reply);
    grpc.ready()
        .await
        .map_err(|e| Status::from_error(Box::new(e)))?;
    let messages = futures_util::stream::unfold(messages, |mut messages| async move {
        messages.recv().await.map(|message| (message, messages))
    });
    let mut request = Request::new(messages);
    *request.metadata_mut() = metadata.clone();
    if let Some(limit) = limit {
        request.set_timeout(limit);
    }
    grpc.streaming(request, path, AsBytes).await
}

pub(super) fn explain(status: &Status) -> String {
    status.source().map_or_else(
        || {
            let name = code_name(code_of(status));
            match status.message() {
                "" => name.to_owned(),
                message => format!("{name}: {message}"),
            }
        },
        root,
    )
}

/// The innermost reason, which is the one that says something.
fn root(error: &dyn std::error::Error) -> String {
    let mut innermost = error;
    while let Some(source) = innermost.source() {
        innermost = source;
    }
    innermost.to_string()
}

pub(super) type Bytes = Vec<u8>;

/// Messages as they are on the wire; what they mean is up to the schema.
#[derive(Debug, Clone, Copy)]
struct AsBytes;

impl Codec for AsBytes {
    type Encode = Bytes;
    type Decode = Bytes;
    type Encoder = Self;
    type Decoder = Self;

    fn encoder(&mut self) -> Self {
        *self
    }

    fn decoder(&mut self) -> Self {
        *self
    }
}

impl Encoder for AsBytes {
    type Item = Bytes;
    type Error = Status;

    fn encode(&mut self, item: Bytes, to: &mut EncodeBuf<'_>) -> Result<(), Status> {
        to.put_slice(&item);
        Ok(())
    }
}

impl Decoder for AsBytes {
    type Item = Bytes;
    type Error = Status;

    fn decode(&mut self, from: &mut DecodeBuf<'_>) -> Result<Option<Bytes>, Status> {
        let mut message = vec![0; from.remaining()];
        from.copy_to_slice(&mut message);
        Ok(Some(message))
    }
}
