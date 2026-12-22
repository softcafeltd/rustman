use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rustman_core::capture::{Capture, CaptureTimings, CapturedBody};
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::history::{HistoryEntry, OmittedContent};
use rustman_core::domain::request::graphql_body;
use rustman_core::domain::resolved::{FieldValue, ResolvedBody, ResolvedRequest};

use super::multipart::{self, Part};
use crate::codegen::{Options, auth_header};

/// A history entry as a captured call. Its `{{variables}}` take the values
/// `env` has now, since history keeps the request as it was written.
pub fn from_history(entry: &HistoryEntry, env: Option<&AppEnvironment>) -> Capture {
    let total_ms = u64::try_from(entry.duration_ms).unwrap_or_default();
    let mut capture = sent(&entry.request.resolve(env));
    capture.started_at = entry.timestamp.saturating_sub(entry.duration_ms.max(0));
    capture.status = u16::try_from(entry.status).ok().filter(|&code| code > 0);
    capture.timings = CaptureTimings {
        wait_ms: total_ms,
        total_ms,
    };
    capture.finished = true;
    for part in &entry.omitted {
        if part.what == OmittedContent::Body {
            capture.request_body.size = part.bytes;
        }
    }
    capture
}

/// What `request` puts on the wire, before any answer. Digest and AWS
/// signatures are left out: they depend on the moment of sending.
pub fn sent(request: &ResolvedRequest<'_>) -> Capture {
    let mut headers: Vec<(String, String)> = request
        .headers
        .iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    if let Some((name, value)) = auth_header(&request.auth, Options::default()) {
        headers.retain(|(known, _)| !known.eq_ignore_ascii_case(&name));
        headers.push((name, value));
    }
    let (bytes, content_type) = body_bytes(&request.body);
    if let Some(content_type) = content_type {
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
        headers.push(("Content-Type".to_owned(), content_type));
    }
    Capture {
        method: request.method.as_str().to_owned(),
        url: request.full_url(),
        request_headers: headers,
        request_body: CapturedBody {
            size: bytes.len() as u64,
            bytes,
        },
        ..Capture::default()
    }
}

/// The body, and its type for a form, whose header the transport writes.
fn body_bytes(body: &ResolvedBody<'_>) -> (Vec<u8>, Option<String>) {
    let decoded = |data: Option<&str>| {
        data.and_then(|data| STANDARD.decode(data).ok())
            .unwrap_or_default()
    };
    match body {
        ResolvedBody::None => (Vec::new(), None),
        ResolvedBody::Json(text) | ResolvedBody::Text(text) => (text.clone().into_bytes(), None),
        ResolvedBody::GraphQl { query, variables } => (
            graphql_body(query, variables)
                .unwrap_or_else(|_| query.clone())
                .into_bytes(),
            None,
        ),
        ResolvedBody::Binary { data, .. } => (decoded(*data), None),
        ResolvedBody::UrlEncoded(pairs) if pairs.is_empty() => (Vec::new(), None),
        ResolvedBody::UrlEncoded(pairs) => (
            multipart::url_encoded(
                pairs
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str())),
            )
            .into_bytes(),
            Some("application/x-www-form-urlencoded".to_owned()),
        ),
        ResolvedBody::Form(fields) if fields.is_empty() => (Vec::new(), None),
        ResolvedBody::Form(fields) => {
            let parts: Vec<Part<'_>> = fields
                .iter()
                .map(|field| match &field.value {
                    FieldValue::Text(text) => Part {
                        name: &field.name,
                        file_name: None,
                        mime_type: None,
                        data: text.clone().into_bytes(),
                    },
                    FieldValue::File {
                        file_name,
                        data,
                        mime_type,
                    } => Part {
                        name: &field.name,
                        file_name: Some(file_name.unwrap_or("file")),
                        mime_type: Some(mime_type.unwrap_or("application/octet-stream")),
                        data: decoded(*data),
                    },
                })
                .collect();
            (multipart::body(&parts), Some(multipart::content_type()))
        }
    }
}
