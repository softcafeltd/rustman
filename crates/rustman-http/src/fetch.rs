use std::sync::{Arc, OnceLock};

use rustman_core::domain::headers::Headers;
use rustman_core::domain::model::Auth;
use rustman_core::domain::request::HttpMethod;
use rustman_core::domain::resolved::{ResolvedBody, ResolvedRequest};
use rustman_core::domain::response::HttpResponse;
use rustman_core::run::{Runner, SendOptions};
use rustman_core::script::{FetchHandle, FetchRequest, ScriptFetch, ScriptResponse};
use tokio::runtime::{Builder, Runtime};

use crate::ReqwestTransport;

const FETCH_WORKERS: usize = 2;

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

fn runtime() -> Result<&'static Runtime, String> {
    RUNTIME
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(FETCH_WORKERS)
                .thread_name("rustman-fetch")
                .enable_all()
                .build()
                .map_err(|e| format!("cannot start the request runtime: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// [`ScriptFetch`] over a [`ReqwestTransport`]: the requests scripts make
/// share the app's client, so its TLS settings, proxy and cookie jar apply.
/// A runtime of its own drives them, because script threads block while one
/// is in flight and the caller's runtime may not be able to run it meanwhile.
#[derive(Debug, Clone)]
pub struct TransportFetch {
    transport: ReqwestTransport,
    body_limit: usize,
}

impl TransportFetch {
    pub fn new(transport: ReqwestTransport, options: SendOptions) -> Self {
        Self {
            transport,
            body_limit: options.body_limit,
        }
    }

    /// The handle that gives a script run `client`'s requests.
    pub fn handle(client: reqwest::Client) -> FetchHandle {
        FetchHandle::new(Arc::new(Self::new(
            ReqwestTransport::new(client),
            SendOptions::default(),
        )))
    }
}

impl ScriptFetch for TransportFetch {
    fn fetch(&self, request: FetchRequest) -> Result<ScriptResponse, String> {
        let method: HttpMethod = request.method.parse()?;
        if !(request.url.starts_with("http://") || request.url.starts_with("https://")) {
            return Err(format!(
                "the URL \"{}\" must start with http:// or https://",
                request.url
            ));
        }
        let mut headers = Headers::default();
        for (name, value) in request.headers {
            headers.push(name, value);
        }
        let body = match request.body {
            Some(text) if !text.is_empty() => ResolvedBody::Text(text),
            _ => ResolvedBody::None,
        };
        let resolved = ResolvedRequest {
            method,
            url: request.url,
            query: Vec::new(),
            headers,
            auth: Auth::None,
            body,
            follow_redirects: true,
            grpc: None,
        };
        let runner = Runner::new(
            self.transport.clone(),
            SendOptions {
                timeout: request.timeout,
                body_limit: self.body_limit,
                retry: None,
            },
        );
        let execution = runtime()?.block_on(runner.execute(resolved));
        let response = HttpResponse::from(execution);
        if let Some(error) = response.error {
            return Err(error);
        }
        Ok(ScriptResponse {
            messages: Vec::new(),
            status: response.status,
            body: response.body,
            reason: response.status_text,
            time_ms: response.duration_ms,
            timings: response.timings,
            headers: response.headers.into_iter().collect(),
        })
    }
}
