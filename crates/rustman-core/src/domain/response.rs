use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::grpc::GrpcStatus;

/// What came back for a sent request, or why nothing did.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: HashMap<String, String>,
    pub body: String,
    /// Decoded bytes read.
    pub body_size: usize,
    /// Body bytes read off the wire, before `Content-Encoding` was decoded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wire_size: Option<u64>,
    /// The body was too large to keep whole; `body` holds only a prefix.
    pub body_stored: bool,
    #[serde(default)]
    pub is_binary: bool,
    /// Raw bytes of a binary body, for the live response's preview only.
    /// Never persisted, so history and collections don't fill with blobs.
    #[serde(skip)]
    pub binary_data: Option<Vec<u8>>,
    pub duration_ms: u64,
    pub error: Option<String>,
    /// The redirects followed to get here, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redirects: Vec<Redirect>,
    /// The request as it went on the wire. Never persisted: it holds
    /// credentials the saved request may only name.
    #[serde(skip)]
    pub sent: Option<SentRequest>,
    /// Times the request was sent; more than one only when it was retried.
    #[serde(default, skip_serializing_if = "is_single_attempt")]
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timings: Option<Timings>,
    /// How a gRPC call ended; `status` is then only the HTTP status that
    /// means the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grpc: Option<GrpcStatus>,
}

impl HttpResponse {
    /// The status code of the protocol that was spoken.
    pub fn code(&self) -> u16 {
        self.grpc.as_ref().map_or(self.status, |grpc| grpc.code)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_us: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_us: Option<u64>,
    pub ttfb_us: u64,
    pub download_us: u64,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_single_attempt(attempts: &u32) -> bool {
    *attempts <= 1
}

/// What a transport put on the wire for the last hop, after auth signing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SentRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<SentHeader>,
    /// The body's text up to a preview limit, or a line naming its parts or
    /// file.
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentHeader {
    pub name: String,
    pub value: String,
    /// The value is a credential, hidden until revealed.
    pub secret: bool,
}

/// What a hidden credential shows instead of its value.
pub const MASKED: &str = "••••••••";

impl SentHeader {
    pub fn shown(&self, reveal: bool) -> &str {
        if self.secret && !reveal {
            MASKED
        } else {
            &self.value
        }
    }
}

impl SentRequest {
    /// The request as HTTP text: request line, headers, blank line, body.
    pub fn raw(&self, reveal: bool) -> String {
        let mut out = format!("{} {}\n", self.method, self.url);
        for header in &self.headers {
            out.push_str(&format!("{}: {}\n", header.name, header.shown(reveal)));
        }
        if !self.body.is_empty() {
            out.push('\n');
            out.push_str(&self.body);
        }
        out
    }
}

/// A redirect that was followed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redirect {
    pub status: u16,
    /// Where it led.
    pub to: String,
}

/// The rich preview a binary response's content type calls for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryPreviewKind {
    Spreadsheet,
    /// A binary type with no richer preview than "Binary response".
    Other,
}

impl HttpResponse {
    /// Which preview `binary_data` should be rendered with, from Content-Type.
    pub fn binary_preview_kind(&self) -> BinaryPreviewKind {
        let content_type = self
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| value.to_ascii_lowercase())
            .unwrap_or_default();

        if content_type.contains("spreadsheet")
            || content_type.contains("ms-excel")
            || content_type.contains("opendocument.spreadsheet")
        {
            BinaryPreviewKind::Spreadsheet
        } else {
            BinaryPreviewKind::Other
        }
    }

    /// Whether the Content-Type is HTML.
    pub fn is_html(&self) -> bool {
        self.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("content-type")
                && value.to_ascii_lowercase().contains("text/html")
        })
    }
}
