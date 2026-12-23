//! Captures of the proxy as something to read: they are recorded as they were
//! sent, compressed bodies included.

use std::time::Duration;

use reqwest::StatusCode;
use rustman_core::capture::{Capture, CapturedBody, MAX_RESPONSE_BODY};
use rustman_core::domain::response::{HttpResponse, SentHeader, SentRequest, Timings};
use rustman_core::run::{BodySize, Execution, Response, TransportError};
use rustman_core::secrets::is_credential_header;

use crate::response::decode_bytes;

const SENT_BODY_SHOWN: usize = 64 * 1024;

/// `capture` with both bodies decoded. Headers stay as they were sent, and
/// so does a body in an encoding Rustman doesn't know.
pub async fn decoded_capture(capture: &Capture) -> Capture {
    Capture {
        request_body: decoded(&capture.request_headers, &capture.request_body).await,
        response_body: decoded(&capture.response_headers, &capture.response_body).await,
        ..capture.clone()
    }
}

async fn decoded(headers: &[(String, String)], body: &CapturedBody) -> CapturedBody {
    let encoding = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-encoding"));
    let Some((_, encoding)) = encoding.filter(|_| !body.bytes.is_empty()) else {
        return body.clone();
    };
    let Some(bytes) = decode_bytes(encoding, &body.bytes, MAX_RESPONSE_BODY).await else {
        return body.clone();
    };
    let kept = bytes.len() as u64;
    let is_cut = body.is_cut() || bytes.len() >= MAX_RESPONSE_BODY;
    CapturedBody {
        bytes,
        size: if is_cut {
            body.size.max(kept + 1)
        } else {
            kept
        },
    }
}

/// The answer of a [`decoded_capture`] as the app shows responses, with the
/// request that got it.
pub fn captured_response(capture: &Capture) -> HttpResponse {
    let sent = Some(sent(capture));
    let outcome = match capture.status {
        Some(status) if capture.error.is_none() => Ok(Response {
            status,
            reason: StatusCode::from_u16(status)
                .ok()
                .and_then(|status| status.canonical_reason())
                .unwrap_or_default()
                .to_owned(),
            headers: capture
                .response_headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect(),
            body: capture.response_body.bytes.clone(),
            truncated: capture.response_body.is_cut(),
            size: BodySize {
                wire: usize::try_from(capture.response_body.size).unwrap_or(usize::MAX),
                decoded: capture.response_body.bytes.len(),
            },
            redirects: Vec::new(),
            sent,
            attempts: 1,
            grpc: None,
            timings: Some(Timings {
                ttfb_us: capture.timings.wait_ms.saturating_mul(1_000),
                download_us: capture
                    .timings
                    .total_ms
                    .saturating_sub(capture.timings.wait_ms)
                    .saturating_mul(1_000),
                ..Timings::default()
            }),
        }),
        _ => {
            let reason = capture.error.as_deref().unwrap_or("No response arrived");
            let mut error = TransportError::new(reason);
            error.sent = sent.map(Box::new);
            Err(error)
        }
    };
    HttpResponse::from(Execution {
        duration: Duration::from_millis(capture.timings.total_ms),
        outcome,
    })
}

fn sent(capture: &Capture) -> SentRequest {
    let shown =
        &capture.request_body.bytes[..capture.request_body.bytes.len().min(SENT_BODY_SHOWN)];
    SentRequest {
        method: capture.method.clone(),
        url: capture.url.clone(),
        headers: capture
            .request_headers
            .iter()
            .map(|(name, value)| SentHeader {
                name: name.clone(),
                value: value.clone(),
                secret: is_credential_header(name),
            })
            .collect(),
        body: String::from_utf8_lossy(shown).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use async_compression::tokio::bufread::GzipEncoder;
    use tokio::io::AsyncReadExt;

    use super::*;

    async fn gzipped(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        GzipEncoder::new(text.as_bytes())
            .read_to_end(&mut out)
            .await
            .unwrap();
        out
    }

    fn answered(encoding: &str, bytes: &[u8], keep: usize) -> Capture {
        let mut capture = Capture {
            method: "GET".into(),
            url: "https://a.test/x".into(),
            status: Some(201),
            request_headers: vec![("Authorization".into(), "Bearer t".into())],
            response_headers: vec![("Content-Encoding".into(), encoding.into())],
            ..Capture::default()
        };
        capture.response_body.add(bytes, keep);
        capture
    }

    #[tokio::test]
    async fn a_compressed_answer_reads_like_one_the_app_got() {
        let capture = answered("GZIP", &gzipped("{\"a\":1}").await, 1_000);
        let response = captured_response(&decoded_capture(&capture).await);
        assert_eq!((response.status, &*response.status_text), (201, "Created"));
        assert_eq!(response.body, "{\"a\":1}");
        assert!(!response.body_stored);
        assert!(response.sent.unwrap().headers[0].secret);
    }

    #[tokio::test]
    async fn a_cut_or_unknown_body_keeps_what_there_is() {
        let text = (0..20_000).map(|n| n.to_string()).collect::<String>();
        let whole = gzipped(&text).await;
        let cut = decoded_capture(&answered("gzip", &whole, whole.len() / 2)).await;
        assert!(cut.response_body.is_cut() && !cut.response_body.bytes.is_empty());
        assert!(text.as_bytes().starts_with(&cut.response_body.bytes));
        assert!(captured_response(&cut).body_stored);

        let unknown = decoded_capture(&answered("dcb", b"raw", 10)).await;
        assert_eq!(unknown.response_body.bytes, b"raw");
        let wrong = decoded_capture(&answered("gzip", b"not gzip", 10)).await;
        assert_eq!(wrong.response_body.bytes, b"not gzip");
    }

    #[test]
    fn a_failed_call_shows_why() {
        let mut capture = answered("", b"", 0);
        capture.status = None;
        assert!(captured_response(&capture).error.is_some());
        capture.error = Some("connection refused".into());
        assert_eq!(
            captured_response(&capture).error.as_deref(),
            Some("connection refused")
        );
    }
}
