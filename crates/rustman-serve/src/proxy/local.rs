//! Answers that don't come from the server that was called.

use bytes::Bytes;
use http_body_util::Full;
use hyper::header::{CONTENT_TYPE, HeaderValue};
use hyper::http::request::Parts;
use hyper::{Response, StatusCode};
use rustman_core::capture::LocalAnswer;
use rustman_core::mime::guess_mime;

use super::Rewrites;
use crate::mock::reply;

const MAX_FILE: u64 = 100 * 1024 * 1024;

pub(super) async fn answer(
    rewrites: &Rewrites,
    from: &LocalAnswer,
    head: &Parts,
    body: Bytes,
) -> Result<Response<Full<Bytes>>, String> {
    match from {
        LocalAnswer::File { path, status } => from_file(path, *status).await,
        LocalAnswer::Mock { collection_id } => match rewrites.mocks.get(collection_id) {
            Some(engine) => Ok(reply(engine, head, body.into()).await.0),
            None => Err("The rule's mock belongs to a collection that is gone".to_owned()),
        },
    }
}

async fn from_file(path: &str, status: u16) -> Result<Response<Full<Bytes>>, String> {
    let unreadable = |error: std::io::Error| format!("{path} can't be read: {error}");
    let known = tokio::fs::metadata(path).await.map_err(unreadable)?;
    if !known.is_file() {
        return Err(format!("{path} is not a file"));
    }
    if known.len() > MAX_FILE {
        return Err(format!("{path} is larger than 100 MB"));
    }
    let bytes = tokio::fs::read(path).await.map_err(unreadable)?;
    let mut response = Response::new(Full::new(bytes.into()));
    *response.status_mut() =
        StatusCode::from_u16(status).map_err(|_| format!("{status} is not a status"))?;
    let content_type = guess_mime(path)
        .and_then(|name| HeaderValue::from_str(&name).ok())
        .unwrap_or(HeaderValue::from_static("application/octet-stream"));
    response.headers_mut().insert(CONTENT_TYPE, content_type);
    Ok(response)
}
