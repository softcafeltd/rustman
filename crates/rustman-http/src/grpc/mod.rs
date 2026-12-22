//! gRPC calls. Messages are described by the server or by `.proto` files
//! and typed as JSON, so no code is generated.

#[cfg(feature = "grpc")]
mod client;
#[cfg(feature = "grpc")]
mod details;
#[cfg(feature = "grpc")]
mod reflection;
#[cfg(feature = "grpc")]
mod schema;
#[cfg(feature = "grpc")]
mod stream;
#[cfg(feature = "grpc")]
mod template;

#[cfg(feature = "grpc")]
pub use client::GrpcClient;
#[cfg(not(feature = "grpc"))]
pub use missing::{GrpcClient, Outbox};
#[cfg(feature = "grpc")]
pub use stream::Outbox;

/// A method a server or a `.proto` file describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrpcMethod {
    /// `package.Service/Method`.
    pub path: String,
    pub is_client_streaming: bool,
    pub is_server_streaming: bool,
    /// A message with every field, as JSON.
    pub template: String,
}

#[cfg(not(feature = "grpc"))]
mod missing {
    use rustman_core::domain::resolved::ResolvedRequest;
    use rustman_core::domain::response::SentRequest;
    use rustman_core::run::{Response, SendOptions};

    use super::GrpcMethod;
    use crate::client::ClientOptions;
    use crate::error::SendError;
    use crate::events::EventSink;

    const MISSING: &str = "This build has no gRPC support.";

    /// There is never one, as no call can be open.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Outbox {}

    impl Outbox {
        pub fn send(&self, _typed: &str) -> Result<(), String> {
            match *self {}
        }
    }

    /// Stands in for the client in a build without gRPC.
    #[derive(Debug, Clone)]
    pub struct GrpcClient;

    impl GrpcClient {
        pub fn new(_options: ClientOptions) -> Self {
            Self
        }

        #[expect(clippy::unused_async, reason = "the same signature as with gRPC")]
        pub async fn methods(
            &self,
            _request: &ResolvedRequest<'_>,
            _options: &SendOptions,
        ) -> Result<Vec<GrpcMethod>, String> {
            Err(MISSING.to_owned())
        }

        #[expect(clippy::unused_async, reason = "the same signature as with gRPC")]
        pub(crate) async fn call(
            &self,
            _request: &ResolvedRequest<'_>,
            _options: &SendOptions,
            _sink: Option<&EventSink>,
            _sent: &mut Option<SentRequest>,
        ) -> Result<Response, SendError> {
            Err(SendError::Grpc(MISSING.to_owned()))
        }
    }
}
