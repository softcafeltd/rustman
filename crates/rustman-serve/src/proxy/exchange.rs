use std::error::Error;
use std::sync::Arc;

use http_body_util::BodyExt;
use hyper::body::{Body, Incoming};
use hyper::header::{CONNECTION, HOST, HeaderMap, HeaderName};
use hyper::{Request, Response, StatusCode};
use rustman_core::capture::Capture;

use super::recorder::{Recording, RequestRecorder, ResponseRecorder};
use super::{ProxyBody, Running, refusal};

/// Headers about one connection, which a proxy must not pass on.
const HOP_BY_HOP: [&str; 9] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

impl Running {
    pub(super) async fn forward(&self, request: Request<Incoming>) -> Response<ProxyBody> {
        let (head, body) = request.into_parts();
        let mut headers = head.headers;
        let url = head.uri.to_string();
        let recording = self
            .server
            .records(head.uri.host().unwrap_or_default())
            .then(|| {
                self.record(Capture {
                    method: head.method.to_string(),
                    url: url.clone(),
                    request_headers: listed(&headers),
                    ..Capture::default()
                })
            });
        remove_hop_by_hop(&mut headers);
        headers.remove(HOST);
        let mut outgoing = self
            .server
            .client
            .request(head.method, url)
            .headers(headers);
        if !body.is_end_stream() {
            let copy = recording.as_ref().map_or_else(Arc::default, |recording| {
                Arc::clone(&recording.request_body)
            });
            outgoing = outgoing.body(reqwest::Body::wrap(RequestRecorder { body, copy }));
        }
        let answered = tokio::select! {
            () = self.cancel.cancelled() => Err("The proxy was stopped".to_owned()),
            answered = outgoing.send() => answered.map_err(|error| reason(&error)),
        };
        match answered {
            Ok(response) => passed_on(response, recording),
            Err(error) => {
                if let Some(mut recording) = recording {
                    recording.capture.error = Some(error.clone());
                }
                refusal(
                    StatusCode::BAD_GATEWAY,
                    &format!("Rustman's capture proxy got no response: {error}"),
                )
            }
        }
    }
}

fn passed_on(response: reqwest::Response, recording: Option<Recording>) -> Response<ProxyBody> {
    let response: hyper::http::Response<reqwest::Body> = response.into();
    let (mut head, body) = response.into_parts();
    let recording = recording.map(|mut recording| {
        recording.capture.status = Some(head.status.as_u16());
        recording.capture.response_headers = listed(&head.headers);
        recording.capture.timings.wait_ms = recording.elapsed_ms();
        recording
    });
    remove_hop_by_hop(&mut head.headers);
    let body = ResponseRecorder { body, recording };
    let mut passed = Response::new(body.boxed_unsync());
    *passed.status_mut() = head.status;
    *passed.headers_mut() = head.headers;
    passed
}

fn listed(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect()
}

fn remove_hop_by_hop(headers: &mut HeaderMap) {
    let named: Vec<HeaderName> = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| name.trim().parse().ok())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in HOP_BY_HOP {
        headers.remove(name);
    }
}

/// The innermost cause of `error`, which names what went wrong.
fn reason(error: &reqwest::Error) -> String {
    let mut cause: &dyn Error = error;
    while let Some(inner) = cause.source() {
        cause = inner;
    }
    cause.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_of_the_connection_are_removed_with_the_ones_it_names() {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("connection", "close, X-Per-Hop"),
            ("x-per-hop", "1"),
            ("proxy-authorization", "Basic x"),
            ("te", "trailers"),
            ("x-kept", "1"),
        ] {
            headers.append(name, value.parse().unwrap());
        }
        remove_hop_by_hop(&mut headers);
        assert_eq!(listed(&headers), [("x-kept".to_owned(), "1".to_owned())]);
    }
}
