use hmac::{Hmac, KeyInit, Mac};
use reqwest::Request;
use reqwest::header::{CONTENT_TYPE, HOST, HeaderName, HeaderValue};
use rustman_core::time::amz_date;
use sha2::{Digest, Sha256};

use crate::error::SendError;

const ALGORITHM: &str = "AWS4-HMAC-SHA256";
const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";
const CONTENT_SHA256: &str = "x-amz-content-sha256";

pub(crate) struct Credentials<'a> {
    pub(crate) access_key: &'a str,
    pub(crate) secret_key: &'a str,
    pub(crate) session_token: &'a str,
    pub(crate) region: &'a str,
    pub(crate) service: &'a str,
}

impl Credentials<'_> {
    fn is_complete(&self) -> bool {
        [self.access_key, self.secret_key, self.region, self.service]
            .iter()
            .all(|part| !part.trim().is_empty())
    }
}

/// Adds `x-amz-date`, the session token when there is one, `x-amz-content-sha256`
/// for s3, and the `Authorization` header that signs `request` with
/// `credentials` as of `unix_seconds`. A body that is a stream (a file
/// upload) can't be hashed, so only s3, which accepts `UNSIGNED-PAYLOAD`,
/// signs one.
pub(crate) fn sign(
    credentials: &Credentials<'_>,
    request: &mut Request,
    unix_seconds: i64,
) -> Result<(), SendError> {
    if !credentials.is_complete() {
        return Err(SendError::SigV4Incomplete);
    }
    let service = credentials.service.trim();
    let payload_hash = match request.body() {
        None => hex(&Sha256::digest([])),
        Some(body) => match body.as_bytes() {
            Some(bytes) => hex(&Sha256::digest(bytes)),
            None if service == "s3" => UNSIGNED_PAYLOAD.to_owned(),
            None => return Err(SendError::SigV4Streaming(service.to_owned())),
        },
    };
    let timestamp = amz_date(unix_seconds);
    let date = &timestamp[..8];

    set(request, "x-amz-date", &timestamp)?;
    if !credentials.session_token.is_empty() {
        set(request, "x-amz-security-token", credentials.session_token)?;
    }
    if service == "s3" {
        set(request, CONTENT_SHA256, &payload_hash)?;
    }

    let signed = signed_headers(request);
    let canonical_headers: String = signed
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect();
    let signed_names = signed
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let canonical_request = format!(
        "{}\n{}\n{}\n{canonical_headers}\n{signed_names}\n{payload_hash}",
        request.method(),
        canonical_path(request, service),
        canonical_query(request),
    );
    let scope = format!(
        "{date}/{}/{service}/aws4_request",
        credentials.region.trim()
    );
    let string_to_sign = format!(
        "{ALGORITHM}\n{timestamp}\n{scope}\n{}",
        hex(&Sha256::digest(canonical_request.as_bytes()))
    );
    let signature = hex(&hmac(
        &signing_key(credentials, date, service),
        string_to_sign.as_bytes(),
    ));
    let authorization = format!(
        "{ALGORITHM} Credential={}/{scope}, SignedHeaders={signed_names}, Signature={signature}",
        credentials.access_key.trim()
    );
    set(request, "authorization", &authorization)
}

fn set(request: &mut Request, name: &str, value: &str) -> Result<(), SendError> {
    let header = HeaderName::from_bytes(name.as_bytes())
        .map_err(|_| SendError::HeaderName(name.to_owned()))?;
    let value =
        HeaderValue::try_from(value).map_err(|_| SendError::HeaderValue(name.to_owned()))?;
    request.headers_mut().insert(header, value);
    Ok(())
}

/// `host`, `content-type` and every `x-amz-*` header, by name, with their
/// values trimmed and inner runs of spaces collapsed.
fn signed_headers(request: &Request) -> Vec<(String, String)> {
    let mut signed: Vec<(String, String)> = request
        .headers()
        .iter()
        .filter(|(name, _)| *name == CONTENT_TYPE || name.as_str().starts_with("x-amz-"))
        .map(|(name, value)| (name.as_str().to_owned(), normalize(value.as_bytes())))
        .collect();
    signed.push((HOST.as_str().to_owned(), host(request)));
    signed.sort();
    signed
}

fn normalize(value: &[u8]) -> String {
    String::from_utf8_lossy(value)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn host(request: &Request) -> String {
    let url = request.url();
    let name = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{name}:{port}"),
        None => name.to_owned(),
    }
}

/// The path with each byte encoded once more, except for s3, which signs it
/// as sent.
fn canonical_path(request: &Request, service: &str) -> String {
    let path = request.url().path();
    let path = if path.is_empty() { "/" } else { path };
    if service == "s3" {
        path.to_owned()
    } else {
        encode(path, false)
    }
}

fn canonical_query(request: &Request) -> String {
    let mut pairs: Vec<(String, String)> = request
        .url()
        .query_pairs()
        .map(|(key, value)| (encode(&key, true), encode(&value, true)))
        .collect();
    pairs.sort();
    pairs
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// Percent-encodes everything but `A-Z a-z 0-9 - _ . ~`, and `/` unless
/// `slash` says to encode it too.
fn encode(text: &str, slash: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            b'/' if !slash => out.push('/'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn signing_key(credentials: &Credentials<'_>, date: &str, service: &str) -> Vec<u8> {
    let secret = format!("AWS4{}", credentials.secret_key.trim());
    let date_key = hmac(secret.as_bytes(), date.as_bytes());
    let region_key = hmac(&date_key, credentials.region.trim().as_bytes());
    let service_key = hmac(&region_key, service.as_bytes());
    hmac(&service_key, b"aws4_request")
}

fn hmac(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes keys of any length");
    mac.update(message);
    mac.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use reqwest::{Method, Url};

    use super::*;

    const EXAMPLE_TIME: i64 = 1_440_938_160;

    fn credentials<'a>(region: &'a str, service: &'a str, token: &'a str) -> Credentials<'a> {
        Credentials {
            access_key: "AKIDEXAMPLE",
            secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
            session_token: token,
            region,
            service,
        }
    }

    fn request(method: Method, url: &str) -> Request {
        Request::new(method, Url::parse(url).unwrap())
    }

    fn authorization(request: &Request) -> String {
        request.headers()["authorization"]
            .to_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn the_get_vanilla_vector_of_the_aws_test_suite_signs_to_its_published_signature() {
        let mut request = request(Method::GET, "https://example.amazonaws.com/");
        sign(
            &credentials("us-east-1", "service", ""),
            &mut request,
            EXAMPLE_TIME,
        )
        .unwrap();
        assert_eq!(
            authorization(&request),
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, \
             SignedHeaders=host;x-amz-date, \
             Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"
        );
        assert_eq!(request.headers()["x-amz-date"], "20150830T123600Z");
    }

    #[test]
    fn the_documented_iam_list_users_example_signs_to_its_published_signature() {
        let mut request = request(
            Method::GET,
            "https://iam.amazonaws.com/?Action=ListUsers&Version=2010-05-08",
        );
        request.headers_mut().insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded; charset=utf-8"),
        );
        sign(
            &credentials("us-east-1", "iam", ""),
            &mut request,
            EXAMPLE_TIME,
        )
        .unwrap();
        assert_eq!(
            authorization(&request),
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/iam/aws4_request, \
             SignedHeaders=content-type;host;x-amz-date, \
             Signature=5d672d79c15b13162d9279b0855cfba6789a8edb4c82c400e06b5924a6f2b5d7"
        );
    }

    #[test]
    fn a_session_token_is_sent_and_signed() {
        let mut request = request(Method::GET, "https://example.amazonaws.com/");
        sign(
            &credentials("us-east-1", "service", "tok"),
            &mut request,
            EXAMPLE_TIME,
        )
        .unwrap();
        assert_eq!(request.headers()["x-amz-security-token"], "tok");
        assert!(
            authorization(&request).contains("SignedHeaders=host;x-amz-date;x-amz-security-token")
        );
    }

    #[test]
    fn query_pairs_are_sorted_and_encoded_and_a_non_default_port_is_in_the_host() {
        let mut request = request(Method::GET, "http://localhost:9000/a%20b/c?z=1&a=x%20y&a=");
        assert_eq!(canonical_query(&request), "a=&a=x%20y&z=1");
        assert_eq!(host(&request), "localhost:9000");
        assert_eq!(canonical_path(&request, "execute-api"), "/a%2520b/c");
        assert_eq!(canonical_path(&request, "s3"), "/a%20b/c");
        sign(
            &credentials("eu-west-1", "s3", ""),
            &mut request,
            EXAMPLE_TIME,
        )
        .unwrap();
        assert_eq!(
            request.headers()[CONTENT_SHA256],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn a_text_body_is_hashed_and_a_stream_is_signed_unsigned_only_for_s3() {
        let mut text = request(Method::POST, "https://example.amazonaws.com/");
        *text.body_mut() = Some(reqwest::Body::from("hello"));
        sign(&credentials("us-east-1", "s3", ""), &mut text, EXAMPLE_TIME).unwrap();
        assert_eq!(
            text.headers()[CONTENT_SHA256],
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );

        let stream = || {
            let mut stream = request(Method::PUT, "https://example.amazonaws.com/");
            let chunks: Vec<Result<&'static str, std::io::Error>> = vec![Ok("part")];
            *stream.body_mut() = Some(reqwest::Body::wrap_stream(futures_util::stream::iter(
                chunks,
            )));
            stream
        };
        let mut s3 = stream();
        sign(&credentials("us-east-1", "s3", ""), &mut s3, EXAMPLE_TIME).unwrap();
        assert_eq!(s3.headers()[CONTENT_SHA256], UNSIGNED_PAYLOAD);
        let mut other = stream();
        let error = sign(
            &credentials("us-east-1", "execute-api", ""),
            &mut other,
            EXAMPLE_TIME,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("execute-api"), "{error}");
        assert!(other.headers().get("authorization").is_none());
    }

    #[test]
    fn missing_credentials_are_an_error_not_an_unsigned_request() {
        for blank in 0..4 {
            let mut parts = ["AKIDEXAMPLE", "secret", "us-east-1", "iam"];
            parts[blank] = " ";
            let credentials = Credentials {
                access_key: parts[0],
                secret_key: parts[1],
                session_token: "",
                region: parts[2],
                service: parts[3],
            };
            let mut request = request(Method::GET, "https://iam.amazonaws.com/");
            assert!(
                sign(&credentials, &mut request, 0).is_err(),
                "field {blank}"
            );
        }
    }
}
