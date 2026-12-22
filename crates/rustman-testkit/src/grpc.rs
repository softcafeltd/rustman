//! A gRPC server that writes raw HTTP/2 messages, so that a test also checks
//! what is on the wire. It answers `shop.v1.Shop` of `fixtures/grpc`.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Request, Response as Reply};
use http_body_util::{BodyExt as _, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

/// The reflection service of each version, to start a shop with.
pub const V1: &str = "/grpc.reflection.v1.ServerReflection/ServerReflectionInfo";
pub const V1_ALPHA: &str = "/grpc.reflection.v1alpha.ServerReflection/ServerReflectionInfo";

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/grpc")
}

pub fn shop_proto() -> PathBuf {
    folder().join("shop.proto")
}

/// A protobuf field that holds bytes, text or another message.
fn field(number: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![number << 3 | 2];
    let mut length = value.len();
    while length > 127 {
        out.push(u8::try_from(length & 127).unwrap() | 128);
        length >>= 7;
    }
    out.push(u8::try_from(length).unwrap());
    out.extend(value);
    out
}

fn framed(message: &[u8]) -> Bytes {
    let length = u32::try_from(message.len()).unwrap().to_be_bytes();
    [&[0], &length[..], message].concat().into()
}

fn trailers(rows: &[(&'static str, &str)]) -> HeaderMap {
    rows.iter()
        .map(|(name, value)| {
            let value = HeaderValue::from_str(value).unwrap();
            (HeaderName::from_static(name), value)
        })
        .collect()
}

type Out = mpsc::Sender<Result<Frame<Bytes>, Infallible>>;

async fn say(out: &Out, message: &[u8]) {
    let _ = out.send(Ok(Frame::data(framed(message)))).await;
}

async fn end(out: &Out, rows: &[(&'static str, &str)]) {
    let _ = out.send(Ok(Frame::trailers(trailers(rows)))).await;
}

/// The messages of a request, one at a time.
struct Heard {
    body: Incoming,
    read: Vec<u8>,
}

impl Heard {
    async fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(head) = self.read.get(1..5) {
                let end = 5 + u32::from_be_bytes(head.try_into().unwrap()) as usize;
                if self.read.len() >= end {
                    let rest = self.read.split_off(end);
                    return Some(std::mem::replace(&mut self.read, rest).split_off(5));
                }
            }
            let frame = self.body.frame().await?.ok()?;
            self.read.extend(frame.into_data().ok()?);
        }
    }
}

/// Answers reflection with the files of `shop.proto`, dependencies only when
/// they are asked for.
async fn describe(heard: &mut Heard, out: &Out) {
    let source = shop_proto();
    let set = protox::compile([source], [folder()]).unwrap();
    while let Some(question) = heard.next().await {
        let asked = String::from_utf8_lossy(question.get(2..).unwrap_or_default()).into_owned();
        let named = |name: &str| set.file.iter().find(|file| file.name() == name);
        let file = match question.first() {
            Some(0x3a) => {
                let service = field(1, &field(1, b"shop.v1.Shop"));
                say(out, &field(6, &service)).await;
                continue;
            }
            Some(0x22) if asked == "shop.v1.Shop" => named("shop.proto"),
            Some(0x1a) if !asked.starts_with("google/") => named(&asked),
            _ => None,
        };
        let answer = match file {
            Some(file) => field(4, &field(1, &prost::Message::encode_to_vec(file))),
            None => field(7, &field(2, b"not found")),
        };
        say(out, &answer).await;
    }
    end(out, &[("grpc-status", "0")]).await;
}

/// `google.rpc.BadRequest` with one violation, in a `google.rpc.Status`.
fn bad_request() -> String {
    use base64::Engine as _;
    let violation = [field(1, b"id"), field(2, b"must not be empty")].concat();
    let any = [
        field(1, b"type.example/google.rpc.BadRequest"),
        field(2, &field(1, &violation)),
    ]
    .concat();
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(field(3, &any))
}

fn id_of(message: &[u8]) -> &[u8] {
    message.get(2..).unwrap_or_default()
}

/// Three items for what is asked; `broken` fails after two, and `endless`
/// waits after them.
async fn watch(heard: &mut Heard, out: &Out) {
    let asked = heard.next().await.unwrap();
    for name in ["one", "two"] {
        let item = [field(1, id_of(&asked)), field(2, name.as_bytes())];
        say(out, &item.concat()).await;
    }
    match id_of(&asked) {
        b"broken" => {
            let rows = [("grpc-status", "8"), ("grpc-message", "too many watchers")];
            return end(out, &rows).await;
        }
        b"endless" => out.closed().await,
        _ => {}
    }
    say(out, &field(2, b"three")).await;
    end(out, &[("grpc-status", "0")]).await;
}

/// One item named after everything that was sent.
async fn fill(heard: &mut Heard, out: &Out) {
    let mut ids = Vec::new();
    while let Some(message) = heard.next().await {
        ids.push(String::from_utf8_lossy(id_of(&message)).into_owned());
    }
    say(out, &field(2, ids.join("+").as_bytes())).await;
    end(out, &[("grpc-status", "0")]).await;
}

/// Every message back as it comes, until there are no more.
async fn chat(heard: &mut Heard, out: &Out) {
    while let Some(message) = heard.next().await {
        say(out, &field(1, id_of(&message))).await;
    }
    end(out, &[("grpc-status", "0"), ("x-took", "3")]).await;
}

async fn answer(request: Request<Incoming>, out: Out, reflection: &'static str) {
    let path = request.uri().path().to_owned();
    let headers = request.headers().clone();
    let mut heard = Heard {
        body: request.into_body(),
        read: Vec::new(),
    };
    if path == reflection {
        return describe(&mut heard, &out).await;
    }
    match path.as_str() {
        "/shop.v1.Shop/GetItem" => {}
        "/shop.v1.Shop/Watch" => return watch(&mut heard, &out).await,
        "/shop.v1.Shop/Fill" => return fill(&mut heard, &out).await,
        "/shop.v1.Shop/Chat" => return chat(&mut heard, &out).await,
        _ => return end(&out, &[("grpc-status", "12")]).await,
    }
    let asked = heard.next().await.unwrap();
    match asked.get(2..) {
        Some(b"slow") => tokio::time::sleep(Duration::from_secs(30)).await,
        None | Some(b"") => {
            let details = bad_request();
            let rows = [
                ("grpc-status", "3"),
                ("grpc-message", "id%20is%20empty"),
                ("grpc-status-details-bin", details.as_str()),
            ];
            end(&out, &rows).await;
        }
        Some(id) => {
            let header = |name: &str| headers.get(name).map_or(&b""[..], |v| v.as_bytes());
            let price = [0x10, 5];
            let item = [
                field(1, id),
                field(2, header("authorization")),
                field(3, header("x-tenant")),
                field(4, &price),
            ];
            say(&out, &item.concat()).await;
            end(&out, &[("grpc-status", "0"), ("x-took", "3")]).await;
        }
    }
}

/// Serves the shop on one connection.
pub async fn serve(
    io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    reflection: &'static str,
) {
    let service = service_fn(async move |request| {
        let (out, frames) = mpsc::channel(4);
        tokio::spawn(answer(request, out, reflection));
        let frames = futures_util::stream::unfold(frames, |mut frames| async move {
            frames.recv().await.map(|frame| (frame, frames))
        });
        let reply = Reply::builder()
            .header("content-type", "application/grpc")
            .header("x-server", "shop")
            .body(StreamBody::new(frames));
        Ok::<_, Infallible>(reply.unwrap())
    });
    let _ = hyper::server::conn::http2::Builder::new(TokioExecutor::new())
        .serve_connection(TokioIo::new(io), service)
        .await;
}

/// Starts a shop on `localhost` and returns its address and the number of
/// connections made to it.
pub async fn shop(reflection: &'static str) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = connections.clone();
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            counted.fetch_add(1, Ordering::Relaxed);
            tokio::spawn(serve(tcp, reflection));
        }
    });
    (format!("localhost:{port}"), connections)
}
