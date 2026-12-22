//! Rustman's transport: [`ReqwestTransport`] sends resolved requests over
//! HTTP, decoding bodies itself so the wire headers and sizes survive, and
//! [`websocket`] drives WebSocket connections.

mod auth;
mod capture;
mod client;
#[cfg(any(feature = "mqtt", feature = "grpc"))]
mod connect;
mod cookies;
mod digest;
mod error;
mod events;
mod fetch;
pub mod grpc;
pub mod mqtt;
mod redirect;
mod request;
mod response;
mod sigv4;
pub mod socketio;
mod timing;
#[cfg(any(feature = "mqtt", feature = "grpc"))]
mod tls;
mod transport;
pub mod websocket;

pub use capture::{captured_response, decoded_capture};
pub use client::{
    ClientCert, ClientOptions, ProxyOptions, TlsOptions, TlsPin, build_client_with,
    try_build_client, try_build_client_with, try_build_forwarding_client,
};
pub use cookies::{CookieJar, StoredCookie};
pub use events::{EventSink, MAX_EVENTS, ReceivedEvent, StreamUpdate};
pub use fetch::TransportFetch;
pub use rustman_core::jwt::{make_jwt, make_jwt_at};
pub use transport::ReqwestTransport;
