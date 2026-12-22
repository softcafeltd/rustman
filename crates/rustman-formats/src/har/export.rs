use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rustman_core::capture::{Capture, CaptureTimings, CapturedBody};
use rustman_core::example::scrub_body;
use rustman_core::secrets::is_credential_header;
use rustman_core::time::iso_timestamp;
use rustman_core::url::parse_query;
use serde_json::{Map, Value, json};

use super::MASKED;
use crate::import::ExportOptions;
use crate::report::{self, masked_query, masked_url};

/// `captures` as a HAR file. Tunnels are left out: nothing of them was seen.
/// Bodies are written as given, so compressed ones are to be decoded first.
///
/// Without secrets, credential headers, cookies, query and form values named
/// like a secret, passwords in URLs and secret fields of JSON bodies are
/// masked, and a body that was cut off is left out, since it can't be read
/// for secrets.
pub fn export(captures: &[Capture], options: ExportOptions) -> String {
    let writer = Writer {
        include_secrets: options.include_secrets,
    };
    let entries: Vec<Value> = captures
        .iter()
        .filter(|capture| !capture.tunnel)
        .map(|capture| writer.entry(capture))
        .collect();
    let file = json!({
        "log": {
            "version": "1.2",
            "creator": { "name": "Rustman", "version": env!("CARGO_PKG_VERSION") },
            "entries": entries,
        }
    });
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// A collection run as a HAR file, without secrets. A run keeps no headers
/// or bodies, and no time for each request: all carry the run's.
pub fn run(entries: &[report::Entry<'_>], started_at: i64) -> String {
    let captures: Vec<Capture> = entries
        .iter()
        .map(|entry| entry.outcome)
        .filter(|outcome| !outcome.skipped)
        .map(|outcome| Capture {
            started_at,
            method: outcome.method.to_owned(),
            url: outcome.url.clone(),
            status: (outcome.status > 0).then_some(outcome.status),
            response_body: CapturedBody {
                bytes: Vec::new(),
                size: outcome.size as u64,
            },
            timings: CaptureTimings {
                wait_ms: outcome.duration_ms,
                total_ms: outcome.duration_ms,
            },
            finished: true,
            error: outcome.error.clone(),
            ..Capture::default()
        })
        .collect();
    export(&captures, ExportOptions::default())
}

struct Writer {
    include_secrets: bool,
}

impl Writer {
    fn entry(&self, capture: &Capture) -> Value {
        let url = if self.include_secrets {
            capture.url.clone()
        } else {
            masked_url(&capture.url)
        };
        let query = url
            .split('#')
            .next()
            .and_then(|url| url.split_once('?'))
            .map_or("", |(_, query)| query);
        let mut request = json!({
            "method": capture.method,
            "url": url,
            "httpVersion": "unknown",
            "cookies": [],
            "headers": self.headers(&capture.request_headers),
            "queryString": named(parse_query(query)),
            "headersSize": -1,
            "bodySize": capture.request_body.size,
        });
        if capture.request_body.size > 0 {
            let mut post = self.body(&capture.request_body, capture.request_type());
            post.insert("mimeType".to_owned(), capture.request_type().into());
            request["postData"] = Value::Object(post);
        }
        let mut content = self.body(&capture.response_body, capture.response_type());
        content.insert("size".to_owned(), capture.response_body.size.into());
        content.insert("mimeType".to_owned(), capture.response_type().into());
        let timings = capture.timings;
        let mut entry = json!({
            "startedDateTime": iso_timestamp(capture.started_at),
            "time": timings.total_ms,
            "request": request,
            "response": {
                "status": capture.status.unwrap_or(0),
                "statusText": "",
                "httpVersion": "unknown",
                "cookies": [],
                "headers": self.headers(&capture.response_headers),
                "content": content,
                "redirectURL": "",
                "headersSize": -1,
                "bodySize": capture.response_body.size,
            },
            "cache": {},
            "timings": {
                "send": 0,
                "wait": timings.wait_ms,
                "receive": timings.total_ms.saturating_sub(timings.wait_ms),
            },
        });
        if let Some(error) = &capture.error {
            entry["comment"] = error.as_str().into();
        }
        entry
    }

    fn headers(&self, headers: &[(String, String)]) -> Value {
        named(headers.iter().map(|(name, value)| {
            let value = if self.include_secrets {
                value.clone()
            } else if is_credential_header(name) || name.eq_ignore_ascii_case("set-cookie") {
                MASKED.to_owned()
            } else if value.contains("://") {
                masked_url(value)
            } else {
                value.clone()
            };
            (name.clone(), value)
        }))
    }

    fn body(&self, body: &CapturedBody, content_type: &str) -> Map<String, Value> {
        let mut fields = Map::new();
        if body.is_cut() {
            let kept = if self.include_secrets {
                body.bytes.len()
            } else {
                0
            };
            fields.insert(
                "comment".to_owned(),
                format!("{kept} of {} bytes are in this file", body.size).into(),
            );
            if !self.include_secrets {
                return fields;
            }
        }
        if body.bytes.is_empty() {
            return fields;
        }
        match std::str::from_utf8(&body.bytes) {
            Ok(text) if self.include_secrets => fields.insert("text".to_owned(), text.into()),
            Ok(text) if content_type.starts_with("application/x-www-form-urlencoded") => {
                fields.insert("text".to_owned(), masked_query(text).into())
            }
            Ok(text) => fields.insert("text".to_owned(), scrub_body(text).into()),
            Err(_) => {
                fields.insert("encoding".to_owned(), "base64".into());
                fields.insert("text".to_owned(), STANDARD.encode(&body.bytes).into())
            }
        };
        fields
    }
}

fn named(pairs: impl IntoIterator<Item = (String, String)>) -> Value {
    pairs
        .into_iter()
        .map(|(name, value)| json!({ "name": name, "value": value }))
        .collect()
}
