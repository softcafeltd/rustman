use std::time::{Duration, Instant};

use reqwest::header::{AUTHORIZATION, HeaderValue, WWW_AUTHENTICATE};
use reqwest::{Client, Request, StatusCode};
use rustman_core::domain::model::Auth;
use rustman_core::domain::request::ApiKeyLocation;
use rustman_core::domain::resolved::ResolvedRequest;
use rustman_core::domain::response::{Redirect, SentHeader, SentRequest, Timings};
use rustman_core::run::{HttpTransport, Response, SendOptions, TransportError};
use rustman_core::secrets::CREDENTIAL_HEADERS;

use crate::error::SendError;
use crate::events::{self, EventSink};
use crate::grpc::GrpcClient;
use crate::request::Built;
use crate::{digest, redirect, request, response, sigv4, timing};

/// [`HttpTransport`] over a reqwest [`Client`], whose cookie store, pool and
/// TLS settings every request shares.
#[derive(Debug, Clone)]
pub struct ReqwestTransport {
    client: Client,
    events: Option<EventSink>,
    grpc: Option<GrpcClient>,
}

impl ReqwestTransport {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            events: None,
            grpc: None,
        }
    }

    /// Hands the events of a `text/event-stream` response to `sink` as they
    /// arrive. The timeout then covers the wait for the response only: the
    /// stream itself may stay open until it is stopped.
    #[must_use]
    pub fn with_events(self, sink: EventSink) -> Self {
        Self {
            events: Some(sink),
            ..self
        }
    }

    /// Lets gRPC requests be sent too, through `client`.
    #[must_use]
    pub fn with_grpc(self, client: GrpcClient) -> Self {
        Self {
            grpc: Some(client),
            ..self
        }
    }

    async fn once(
        &self,
        request: ResolvedRequest<'_>,
        options: &SendOptions,
        sent: &mut Option<SentRequest>,
    ) -> Result<Response, SendError> {
        if request.grpc.is_none() {
            return exchange(self, request, options, sent).await;
        }
        match &self.grpc {
            Some(grpc) => {
                grpc.call(&request, options, self.events.as_ref(), sent)
                    .await
            }
            None => Err(SendError::Grpc("gRPC can't be used here.".to_owned())),
        }
    }
}

impl HttpTransport for ReqwestTransport {
    async fn send(
        &self,
        request: ResolvedRequest<'_>,
        options: &SendOptions,
    ) -> Result<Response, TransportError> {
        let Some(retry) = options.retry.filter(|retry| retry.count > 0) else {
            return self.attempt(request, options).await;
        };
        let mut made = 1;
        loop {
            let mut outcome = self.attempt(request.clone(), options).await;
            match &mut outcome {
                Ok(response) => response.attempts = made,
                Err(error) => error.attempts = made,
            }
            let Some(wait) = retry.next_wait(made, &outcome) else {
                return outcome;
            };
            tokio::time::sleep(wait).await;
            made += 1;
        }
    }
}

impl ReqwestTransport {
    async fn attempt(
        &self,
        request: ResolvedRequest<'_>,
        options: &SendOptions,
    ) -> Result<Response, TransportError> {
        let mut sent = None;
        match self.once(request, options, &mut sent).await {
            Ok(mut response) => {
                response.sent = sent;
                Ok(response)
            }
            Err(e) => {
                let mut error = if e.is_retryable() {
                    TransportError::retryable(e.to_string())
                } else {
                    TransportError::new(e.to_string())
                };
                error.sent = sent.map(Box::new);
                Err(error)
            }
        }
    }
}

/// Sends `request`, following redirects by hand (see [`redirect::follow`]),
/// all within one timeout.
async fn exchange(
    transport: &ReqwestTransport,
    request: ResolvedRequest<'_>,
    options: &SendOptions,
    sent: &mut Option<SentRequest>,
) -> Result<Response, SendError> {
    let ReqwestTransport { client, events, .. } = transport;
    let deadline = Instant::now() + options.timeout;
    let body_summary = request.body.sent_summary(SENT_BODY_PREVIEW);
    let api_key_header = match &request.auth {
        Auth::ApiKey {
            name,
            location: ApiKeyLocation::Header,
            ..
        } => Some(name.clone()),
        _ => None,
    };
    let auth = request.auth.clone();
    let follow_redirects = request.follow_redirects;
    let Built {
        request: mut next,
        has_payload,
    } = request::build(client, request)?;
    if let Auth::AwsSigV4 {
        access_key,
        secret_key,
        session_token,
        region,
        service,
    } = &auth
    {
        let credentials = sigv4::Credentials {
            access_key,
            secret_key,
            session_token,
            region,
            service,
        };
        let now = rustman_core::time::now_millis().div_euclid(1000);
        sigv4::sign(&credentials, &mut next, now)?;
    }
    let mut redirects = Vec::new();
    let mut answered_challenge = false;
    let mut dns = None;
    let mut connect = None;
    loop {
        // A streamed body (a multipart upload) can't be sent twice, so its
        // redirect is returned rather than followed.
        let again = next.try_clone();
        if events.is_none() {
            *next.timeout_mut() = Some(deadline.saturating_duration_since(Instant::now()));
        }
        *sent = Some(snapshot(&next, &body_summary, api_key_header.as_deref()));
        let host = next.url().host_str().map(str::to_owned);
        let hop_started = Instant::now();
        let response = match events {
            Some(_) => within(deadline, client.execute(next)).await?,
            None => client.execute(next).await,
        }
        .map_err(SendError::Transport)?;
        let ttfb = hop_started.elapsed();
        if let Some(setup) = host.as_deref().and_then(timing::claim) {
            dns = sum(dns, setup.dns);
            connect = sum(connect, Some(setup.connect));
        }
        if !answered_challenge
            && response.status() == StatusCode::UNAUTHORIZED
            && let Auth::Digest { user, pass } = &auth
            && !user.is_empty()
            && let Some(retry) = again
                .as_ref()
                .and_then(|sent| answer_challenge(sent, &response, user, pass))
        {
            answered_challenge = true;
            next = retry;
            continue;
        }
        let followed = again
            .zip(redirect::target(&response))
            .filter(|_| follow_redirects);
        let Some((again, to)) = followed else {
            let download_started = Instant::now();
            let limit = options.body_limit;
            let mut out = read_body(response, events.as_ref(), limit, deadline).await?;
            out.redirects = redirects;
            out.timings = Some(Timings {
                dns_us: dns.map(micros),
                connect_us: connect.map(micros),
                ttfb_us: micros(ttfb),
                download_us: micros(download_started.elapsed()),
            });
            return Ok(out);
        };
        if redirects.len() == redirect::MAX_REDIRECTS {
            return Err(SendError::TooManyRedirects);
        }
        redirects.push(Redirect {
            status: response.status().as_u16(),
            to: to.to_string(),
        });
        next = redirect::follow(again, response.status(), to, has_payload)?;
    }
}

async fn read_body(
    response: reqwest::Response,
    events: Option<&EventSink>,
    limit: usize,
    deadline: Instant,
) -> Result<Response, SendError> {
    match events {
        Some(sink) if events::is_event_stream(&response) => {
            Ok(events::read(response, sink, limit).await)
        }
        Some(_) => within(deadline, response::read(response, limit)).await?,
        None => response::read(response, limit).await,
    }
}

async fn within<T>(deadline: Instant, work: impl Future<Output = T>) -> Result<T, SendError> {
    tokio::time::timeout_at(deadline.into(), work)
        .await
        .map_err(|_| SendError::TimedOut)
}

fn sum(total: Option<Duration>, more: Option<Duration>) -> Option<Duration> {
    match (total, more) {
        (None, other) | (other, None) => other,
        (Some(a), Some(b)) => Some(a + b),
    }
}

pub(crate) fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// Bytes of a text body the Request tab shows.
pub(crate) const SENT_BODY_PREVIEW: usize = 64 * 1024;

pub(crate) fn is_credential(header: &str, api_key_header: Option<&str>) -> bool {
    CREDENTIAL_HEADERS
        .iter()
        .chain(["X-Amz-Security-Token"].iter())
        .chain(api_key_header.iter())
        .any(|secret| secret.eq_ignore_ascii_case(header))
}

/// `request` as it is about to go out. Credential headers, and the API key
/// header the auth added, are marked secret.
fn snapshot(request: &Request, body: &str, api_key_header: Option<&str>) -> SentRequest {
    SentRequest {
        method: request.method().as_str().to_owned(),
        url: request.url().to_string(),
        headers: request
            .headers()
            .iter()
            .map(|(name, value)| SentHeader {
                name: name.as_str().to_owned(),
                value: String::from_utf8_lossy(value.as_bytes()).into_owned(),
                secret: is_credential(name.as_str(), api_key_header),
            })
            .collect(),
        body: if request.body().is_some() {
            body.to_owned()
        } else {
            String::new()
        },
    }
}

/// `sent` again, carrying the Digest `Authorization` that answers the
/// challenge in `response`. `None` when the server sent no challenge Rustman
/// can answer, or `sent` can't be sent twice.
fn answer_challenge(
    sent: &Request,
    response: &reqwest::Response,
    user: &str,
    pass: &str,
) -> Option<Request> {
    let headers = response
        .headers()
        .get_all(WWW_AUTHENTICATE)
        .iter()
        .filter_map(|value| value.to_str().ok());
    let challenge = digest::parse_challenge(headers)?;
    let mut retry = sent.try_clone()?;
    let url = sent.url();
    let uri = match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    };
    let body = sent
        .body()
        .and_then(|body| body.as_bytes())
        .unwrap_or_default();
    let cnonce = uuid::Uuid::new_v4().simple().to_string()[..16].to_owned();
    let header = digest::authorization(
        &challenge,
        user,
        pass,
        sent.method().as_str(),
        &uri,
        body,
        &cnonce,
    );
    retry
        .headers_mut()
        .insert(AUTHORIZATION, HeaderValue::try_from(header).ok()?);
    Some(retry)
}
