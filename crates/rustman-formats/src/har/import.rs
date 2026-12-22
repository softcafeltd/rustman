use std::collections::HashSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rustman_core::capture::{Capture, CapturedBody};
use rustman_core::domain::collection::Collection;
use rustman_core::domain::group::ImportedCollection;
use serde_json::Value;

use super::multipart::{self, Part};
use crate::import::ImportOutcome;

const STATIC_RESOURCES: [&str; 6] = [
    "font",
    "image",
    "media",
    "script",
    "stylesheet",
    "texttrack",
];
const STATIC_TYPES: [&str; 5] = ["audio/", "font/", "image/", "text/css", "video/"];

/// Which entries of a file are left out of the import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HarOptions {
    /// Keep one of several calls with the same method, URL and body.
    pub skip_repeats: bool,
    /// Leave out what a page loads to show itself: images, styles, scripts
    /// and fonts.
    pub skip_static: bool,
}

impl Default for HarOptions {
    fn default() -> Self {
        Self {
            skip_repeats: true,
            skip_static: true,
        }
    }
}

/// The calls of a HAR file as one collection. What was left out is counted
/// in the warnings.
pub fn import(text: &str, options: HarOptions) -> Result<ImportOutcome, String> {
    let file: Value =
        serde_json::from_str(text).map_err(|e| format!("it is not valid JSON: {e}"))?;
    let entries = file["log"]["entries"]
        .as_array()
        .ok_or("it has no list of entries")?;
    let mut collection = Collection::new("HAR import".to_owned());
    let mut requests = Vec::new();
    let mut seen = HashSet::new();
    let (mut repeated, mut statics, mut unsupported) = (0, 0, 0);
    for entry in entries {
        let call = read_call(&entry["request"]);
        let is_http = ["http://", "https://"].iter().any(|scheme| {
            call.url
                .get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        });
        let Some(mut request) = call.to_request(&collection.id).filter(|_| is_http) else {
            unsupported += 1;
            continue;
        };
        if options.skip_static && call.method.eq_ignore_ascii_case("GET") && is_static(entry) {
            statics += 1;
            continue;
        }
        if options.skip_repeats
            && !seen.insert((
                request.method.as_str(),
                call.url.clone(),
                call.request_body.bytes.clone(),
            ))
        {
            repeated += 1;
            continue;
        }
        if requests.is_empty()
            && let Some(host) = host_of(&call.url)
        {
            collection.name = format!("{host} (HAR)");
        }
        request.sort_order = i64::try_from(requests.len()).unwrap_or(i64::MAX);
        requests.push(request);
    }
    let warnings: Vec<String> = [
        (repeated, "repeated call", ""),
        (statics, "static file", " (images, styles, scripts, fonts)"),
        (
            unsupported,
            "entry",
            " Rustman can't send (another method, or not http)",
        ),
    ]
    .into_iter()
    .filter(|&(count, _, _)| count > 0)
    .map(|(count, noun, detail)| format!("{} left out{detail}", counted(count, noun)))
    .collect();
    if requests.is_empty() {
        return Err(if warnings.is_empty() {
            "it holds no calls".to_owned()
        } else {
            format!("no call is left to import: {}", warnings.join("; "))
        });
    }
    Ok(ImportOutcome {
        collections: vec![ImportedCollection {
            collection,
            requests,
            groups: Vec::new(),
            flows: Vec::new(),
        }],
        warnings,
        spec: None,
    })
}

fn counted(count: usize, noun: &str) -> String {
    match (count, noun) {
        (1, noun) => format!("1 {noun}"),
        (count, "entry") => format!("{count} entries"),
        (count, noun) => format!("{count} {noun}s"),
    }
}

fn host_of(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    (!host.is_empty()).then_some(host)
}

fn text_of<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_default()
}

fn named_values(list: &Value) -> impl Iterator<Item = (&str, &str)> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|row| (text_of(row, "name"), text_of(row, "value")))
        .filter(|(name, _)| !name.is_empty())
}

fn has(headers: &[(String, String)], name: &str) -> bool {
    headers
        .iter()
        .any(|(known, _)| known.eq_ignore_ascii_case(name))
}

fn read_call(request: &Value) -> Capture {
    let mut headers: Vec<(String, String)> = named_values(&request["headers"])
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    let cookies: Vec<String> = named_values(&request["cookies"])
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    if !cookies.is_empty() && !has(&headers, "cookie") {
        headers.push(("Cookie".to_owned(), cookies.join("; ")));
    }
    let (bytes, content_type) = read_body(&request["postData"]);
    if let Some(boundary_type) = content_type {
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
        headers.push(("Content-Type".to_owned(), boundary_type));
    } else if !bytes.is_empty() && !has(&headers, "content-type") {
        let mime_type = text_of(&request["postData"], "mimeType");
        if !mime_type.is_empty() {
            headers.push(("Content-Type".to_owned(), mime_type.to_owned()));
        }
    }
    Capture {
        method: text_of(request, "method").to_owned(),
        url: text_of(request, "url").to_owned(),
        request_headers: headers,
        request_body: CapturedBody {
            size: bytes.len() as u64,
            bytes,
        },
        ..Capture::default()
    }
}

/// The body, and its type when that has to replace the header because the
/// body was put together here.
fn read_body(post: &Value) -> (Vec<u8>, Option<String>) {
    let text = text_of(post, "text");
    if !text.is_empty() {
        let decoded = (text_of(post, "encoding") == "base64")
            .then(|| STANDARD.decode(text).ok())
            .flatten();
        return (decoded.unwrap_or_else(|| text.as_bytes().to_vec()), None);
    }
    let params = post["params"].as_array().map_or(&[][..], Vec::as_slice);
    if params.is_empty() {
        return (Vec::new(), None);
    }
    if !text_of(post, "mimeType").starts_with("multipart/") {
        let encoded = multipart::url_encoded(named_values(&post["params"]));
        return (encoded.into_bytes(), None);
    }
    let parts: Vec<Part<'_>> = params
        .iter()
        .map(|param| Part {
            name: text_of(param, "name"),
            file_name: param["fileName"].as_str(),
            mime_type: param["contentType"].as_str(),
            data: text_of(param, "value").as_bytes().to_vec(),
        })
        .collect();
    (multipart::body(&parts), Some(multipart::content_type()))
}

/// Judged by what the browser says it loaded, else by the response's type.
fn is_static(entry: &Value) -> bool {
    if let Some(kind) = entry["_resourceType"].as_str() {
        return STATIC_RESOURCES.contains(&kind);
    }
    let mime_type = text_of(&entry["response"]["content"], "mimeType").to_ascii_lowercase();
    STATIC_TYPES.iter().any(|kind| mime_type.starts_with(kind)) || mime_type.contains("javascript")
}
