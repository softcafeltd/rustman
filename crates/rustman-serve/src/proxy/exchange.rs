use std::error::Error;
use std::sync::{Arc, PoisonError};

use bytes::Bytes;
use http_body_util::BodyExt;
use hyper::body::{Body, Incoming};
use hyper::header::{
    ACCEPT_ENCODING, CONNECTION, CONTENT_LENGTH, HOST, HeaderMap, HeaderName, HeaderValue,
};
use hyper::{Method, Request, Response, StatusCode};
use rustman_core::capture::{
    Capture, HeaderEdit, MAX_REQUEST_BODY, PausedMessage, RulePlan, Verdict, plan,
};

use super::hold::HELD_FOR;
use super::recorder::{Recording, RequestRecorder, ResponseRecorder};
use super::resumed::Resumed;
use super::{BoxError, ProxyBody, Rewrites, Running, local, refusal};
use crate::mock::{MAX_BODY, read_body};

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

const ABORTED: &str = "Aborted at a breakpoint";
const STOPPED: &str = "The proxy was stopped";

/// A request on its way to the server.
struct Outgoing {
    method: Method,
    url: String,
    headers: HeaderMap,
    body: Resumed<Incoming>,
}

impl Running {
    /// Passes `request` on as the rules say. Its capture holds the call as
    /// the client sent it and the answer as the client got it.
    pub(super) async fn forward(&self, request: Request<Incoming>) -> Response<ProxyBody> {
        let (head, body) = request.into_parts();
        let url = head.uri.to_string();
        let rewrites = self.server.rewrites();
        let plan = plan(&rewrites.rules, head.method.as_str(), &url);
        let mut recording = self
            .server
            .records(head.uri.host().unwrap_or_default())
            .then(|| {
                self.record(Capture {
                    method: head.method.to_string(),
                    url: url.clone(),
                    request_headers: listed(&head.headers),
                    note: plan.summary(),
                    ..Capture::default()
                })
            });
        let call = Outgoing {
            method: head.method,
            url: plan.url.clone().unwrap_or(url),
            headers: head.headers,
            body: Resumed::untouched(body),
        };
        match self.exchange(call, &plan, &rewrites, &mut recording).await {
            Ok(response) => response,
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

    async fn exchange(
        &self,
        mut call: Outgoing,
        plan: &RulePlan,
        rewrites: &Rewrites,
        recording: &mut Option<Recording>,
    ) -> Result<Response<ProxyBody>, String> {
        if !plan.delay.is_zero() {
            tokio::select! {
                () = self.cancel.cancelled() => return Err(STOPPED.to_owned()),
                () = tokio::time::sleep(plan.delay) => {}
            }
        }
        remove_hop_by_hop(&mut call.headers);
        call.headers.remove(HOST);
        if plan.pause_response {
            // Only a body that isn't compressed can be edited.
            call.headers
                .insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        }
        edit(&mut call.headers, &plan.request_headers);
        let mut is_recorded = false;
        if plan.pause_request {
            (call, is_recorded) = self.pause_request(call, recording).await?;
        }
        let copy = recording
            .as_ref()
            .filter(|_| !is_recorded)
            .map_or_else(Arc::default, |recording| {
                Arc::clone(&recording.request_body)
            });
        let body = RequestRecorder {
            body: call.body,
            copy,
        };
        if let Some(from) = &plan.local {
            let (mut head, ()) = Request::new(()).into_parts();
            head.method = call.method;
            head.uri = call.url.parse().map_err(|_| not_a_url(&call.url))?;
            head.headers = call.headers;
            let body = read_body(body)
                .await
                .map_err(|status| format!("The request can't be read ({status})"))?;
            let response = tokio::select! {
                () = self.cancel.cancelled() => return Err(STOPPED.to_owned()),
                response = local::answer(rewrites, from, &head, body) => response?,
            };
            return self.answered(response, plan, recording).await;
        }
        let mut outgoing = self
            .server
            .client
            .request(call.method, call.url)
            .headers(call.headers);
        if !body.is_end_stream() {
            outgoing = outgoing.body(reqwest::Body::wrap(body));
        }
        let response = tokio::select! {
            () = self.cancel.cancelled() => return Err(STOPPED.to_owned()),
            response = outgoing.send() => response.map_err(|error| reason(&error))?,
        };
        let response: hyper::http::Response<reqwest::Body> = response.into();
        self.answered(response, plan, recording).await
    }

    /// The call as it goes on, and whether its body is recorded already.
    async fn pause_request(
        &self,
        call: Outgoing,
        recording: &mut Option<Recording>,
    ) -> Result<(Outgoing, bool), String> {
        let (body, whole) = call
            .body
            .read_whole(MAX_BODY, HELD_FOR)
            .await
            .map_err(|error| format!("The request broke off: {error}"))?;
        let mut call = Outgoing { body, ..call };
        let Some(whole) = whole else {
            note(recording, "too long to pause");
            return Ok((call, false));
        };
        if let Some(recording) = recording {
            recording
                .request_body
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .add(&whole, MAX_REQUEST_BODY);
        }
        let message = PausedMessage {
            method: call.method.to_string(),
            url: call.url.clone(),
            status: None,
            headers: listed(&call.headers),
            body: whole.to_vec(),
        };
        match self.hold(message).await {
            Verdict::Abort => return Err(ABORTED.to_owned()),
            Verdict::Continue => {}
            Verdict::ContinueWith(edited) => {
                note(recording, "request edited at a breakpoint");
                call.method = Method::from_bytes(edited.method.as_bytes())
                    .map_err(|_| format!("{} is not a method", edited.method))?;
                call.headers = edited_headers(&edited, &whole)?;
                call.url = edited.url;
                call.body = Resumed::whole(edited.body.into());
            }
        }
        Ok((call, true))
    }

    async fn answered<B>(
        &self,
        response: Response<B>,
        plan: &RulePlan,
        recording: &mut Option<Recording>,
    ) -> Result<Response<ProxyBody>, String>
    where
        B: Body<Data = Bytes> + Send + Unpin + 'static,
        B::Error: Into<BoxError>,
    {
        let (mut head, body) = response.into_parts();
        let mut body = Resumed::untouched(body);
        if let Some(recording) = recording {
            recording.capture.timings.wait_ms = recording.elapsed_ms();
        }
        edit(&mut head.headers, &plan.response_headers);
        if plan.pause_response {
            let whole;
            (body, whole) = body
                .read_whole(MAX_BODY, HELD_FOR)
                .await
                .map_err(|error| format!("The response broke off: {}", error.into()))?;
            if let Some(whole) = whole {
                let message = PausedMessage {
                    status: Some(head.status.as_u16()),
                    headers: listed(&head.headers),
                    body: whole.to_vec(),
                    ..PausedMessage::default()
                };
                match self.hold(message).await {
                    Verdict::Abort => return Err(ABORTED.to_owned()),
                    Verdict::Continue => {}
                    Verdict::ContinueWith(edited) => {
                        note(recording, "response edited at a breakpoint");
                        head.status = edited
                            .status
                            .and_then(|status| StatusCode::from_u16(status).ok())
                            .ok_or("The edited status is not a status")?;
                        head.headers = edited_headers(&edited, &whole)?;
                        body = Resumed::whole(edited.body.into());
                    }
                }
            } else {
                note(recording, "response too long to pause");
            }
        }
        let recording = recording.take().map(|mut recording| {
            recording.capture.status = Some(head.status.as_u16());
            recording.capture.response_headers = listed(&head.headers);
            recording
        });
        remove_hop_by_hop(&mut head.headers);
        let body = ResponseRecorder { body, recording };
        let mut passed = Response::new(body.boxed_unsync());
        *passed.status_mut() = head.status;
        *passed.headers_mut() = head.headers;
        Ok(passed)
    }
}

fn not_a_url(url: &str) -> String {
    format!("{url} is not a URL")
}

/// Adds what happened to the call to its capture.
fn note(recording: &mut Option<Recording>, happened: &str) {
    let Some(recording) = recording else {
        return;
    };
    recording.capture.note = Some(match recording.capture.note.take() {
        Some(note) => format!("{note}, {happened}"),
        None => format!("Changed by rules: {happened}"),
    });
}

/// Rules whose header can't be sent are passed over.
fn edit(headers: &mut HeaderMap, edits: &[HeaderEdit]) {
    for edit in edits {
        match edit {
            HeaderEdit::Remove(name) => {
                headers.remove(name.trim());
            }
            HeaderEdit::Set(name, value) => {
                if let (Ok(name), Ok(value)) = (
                    HeaderName::from_bytes(name.trim().as_bytes()),
                    HeaderValue::from_bytes(value.as_bytes()),
                ) {
                    headers.insert(name, value);
                }
            }
        }
    }
}

/// The headers of a message edited at a breakpoint. The length of a body is
/// counted again, except where a header only tells it, as for `HEAD`.
fn edited_headers(edited: &PausedMessage, body_before: &[u8]) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    for (name, value) in &edited.headers {
        let parsed = HeaderName::from_bytes(name.as_bytes())
            .ok()
            .zip(HeaderValue::from_bytes(value.as_bytes()).ok());
        let (name, value) = parsed.ok_or_else(|| format!("The header {name} can't be sent"))?;
        headers.append(name, value);
    }
    remove_hop_by_hop(&mut headers);
    if !edited.body.is_empty() || !body_before.is_empty() {
        headers.remove(CONTENT_LENGTH);
    }
    Ok(headers)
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
