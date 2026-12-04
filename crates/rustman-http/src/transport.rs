use std::time::Instant;

use reqwest::header::{AUTHORIZATION, HeaderValue, WWW_AUTHENTICATE};
use reqwest::{Client, Request, StatusCode};
use rustman_core::domain::model::Auth;
use rustman_core::domain::resolved::ResolvedRequest;
use rustman_core::domain::response::Redirect;
use rustman_core::run::{HttpTransport, Response, SendOptions, TransportError};

use crate::error::SendError;
use crate::request::Built;
use crate::{digest, redirect, request, response, sigv4};

/// [`HttpTransport`] over a reqwest [`Client`], whose cookie store, pool and
/// TLS settings every request shares.
#[derive(Debug, Clone)]
pub struct ReqwestTransport {
    client: Client,
}

impl ReqwestTransport {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

impl HttpTransport for ReqwestTransport {
    async fn send(
        &self,
        request: ResolvedRequest<'_>,
        options: &SendOptions,
    ) -> Result<Response, TransportError> {
        exchange(&self.client, request, options)
            .await
            .map_err(|e| TransportError::new(e.to_string()))
    }
}

/// Sends `request`, following redirects by hand (see [`redirect::follow`]),
/// all within one timeout.
async fn exchange(
    client: &Client,
    request: ResolvedRequest<'_>,
    options: &SendOptions,
) -> Result<Response, SendError> {
    let deadline = Instant::now() + options.timeout;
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
    loop {
        // A streamed body (a multipart upload) can't be sent twice, so its
        // redirect is returned rather than followed.
        let again = next.try_clone();
        *next.timeout_mut() = Some(deadline.saturating_duration_since(Instant::now()));
        let response = client.execute(next).await.map_err(SendError::Transport)?;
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
            let mut out = response::read(response, options.body_limit).await?;
            out.redirects = redirects;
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
