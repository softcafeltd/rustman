//! A captured call as a request that can be edited and sent again.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::Capture;
use crate::domain::collection::SavedRequest;
use crate::domain::request::{
    AuthType, BinaryFile, BodyType, FormField, FormFieldType, HttpMethod, KeyValue,
    sync_params_from_url,
};
use crate::url::{parse_query, path_of};

/// Headers the transport writes itself, or that belong to one connection.
const TRANSPORT_HEADERS: [&str; 9] = [
    "accept-encoding",
    "connection",
    "content-length",
    "host",
    "keep-alive",
    "proxy-authorization",
    "proxy-connection",
    "transfer-encoding",
    "upgrade",
];

impl Capture {
    /// This call as a request of `collection_id` that sends the same again,
    /// or `None` for a tunnel or a method Rustman has none for.
    pub fn to_request(&self, collection_id: &str) -> Option<SavedRequest> {
        let method: HttpMethod = self.method.parse().ok().filter(|_| !self.tunnel)?;
        let name = format!("{} {}", method.as_str(), shown_path(&self.url));
        let mut request = SavedRequest::new_in(collection_id.to_owned(), name);
        request.method = method;
        request.url.clone_from(&self.url);
        request.params = sync_params_from_url(&self.url, &[]);
        request.auth_type = AuthType::None;
        request.headers = self
            .request_headers
            .iter()
            .filter(|(name, _)| !name.starts_with(':') && !is_transport_header(name))
            .map(|(name, value)| KeyValue {
                key: name.clone(),
                value: value.clone(),
                ..KeyValue::new_empty()
            })
            .collect();
        self.fill_body(&mut request);
        Some(request)
    }

    pub fn request_type(&self) -> &str {
        content_type(&self.request_headers)
    }

    pub fn response_type(&self) -> &str {
        content_type(&self.response_headers)
    }

    fn fill_body(&self, request: &mut SavedRequest) {
        let bytes = &self.request_body.bytes;
        if bytes.is_empty() {
            return;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            request.body_type = BodyType::Binary;
            request.binary_file = BinaryFile {
                file_name: Some("body".to_owned()),
                file_data: Some(STANDARD.encode(bytes)),
                mime_type: None,
            };
            return;
        };
        let content_type = self.request_type().to_ascii_lowercase();
        let media_type = content_type.split(';').next().unwrap_or_default().trim();
        if media_type == "application/x-www-form-urlencoded" {
            request.body_type = BodyType::UrlEncoded;
            request.form_data_fields = parse_query(text).into_iter().map(text_field).collect();
            request
                .headers
                .retain(|row| !row.key.eq_ignore_ascii_case("content-type"));
            return;
        }
        text.clone_into(&mut request.body);
        request.body_type = match media_type {
            kind if kind.ends_with("json") => BodyType::Json,
            kind if kind.ends_with("xml") => BodyType::Xml,
            "text/html" => BodyType::Html,
            kind if kind.ends_with("javascript") => BodyType::JavaScript,
            _ => BodyType::Text,
        };
    }
}

fn shown_path(url: &str) -> &str {
    match path_of(url) {
        "" => "/",
        path => path,
    }
}

fn is_transport_header(name: &str) -> bool {
    TRANSPORT_HEADERS
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
}

fn content_type(headers: &[(String, String)]) -> &str {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map_or("", |(_, value)| value)
}

fn text_field((key, value): (String, String)) -> FormField {
    FormField {
        id: uuid::Uuid::new_v4().to_string(),
        key,
        value,
        field_type: FormFieldType::Text,
        enabled: true,
        file_name: None,
        file_data: None,
        mime_type: None,
        description: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::MAX_REQUEST_BODY;

    fn capture(content_type: &str, body: &[u8]) -> Capture {
        let mut capture = Capture {
            method: "POST".into(),
            url: "https://api.test/items?a=1&b=x%20y".into(),
            request_headers: vec![
                (":authority".into(), "api.test".into()),
                ("Host".into(), "api.test".into()),
                ("Content-Length".into(), "9".into()),
                ("Content-Type".into(), content_type.into()),
                ("X-Mine".into(), "1".into()),
            ],
            ..Capture::default()
        };
        capture.request_body.add(body, MAX_REQUEST_BODY);
        capture
    }

    fn headers(request: &SavedRequest) -> Vec<&str> {
        request.headers.iter().map(|row| row.key.as_str()).collect()
    }

    #[test]
    fn a_call_becomes_a_request_that_sends_the_same() {
        let request = capture("application/json; charset=utf-8", b"{\"a\":1}")
            .to_request("c")
            .unwrap();
        assert_eq!(request.name, "POST /items");
        assert_eq!(headers(&request), ["Content-Type", "X-Mine"]);
        assert_eq!(
            (request.body_type.clone(), request.body.as_str()),
            (BodyType::Json, "{\"a\":1}")
        );
        let sent = request.resolve(None);
        assert_eq!(sent.full_url(), "https://api.test/items?a=1&b=x%20y");
    }

    #[test]
    fn a_form_becomes_rows_and_bytes_become_a_file() {
        let form = capture("application/x-www-form-urlencoded", b"q=a+b&empty=")
            .to_request("c")
            .unwrap();
        let rows: Vec<_> = form
            .form_data_fields
            .iter()
            .map(|field| (field.key.as_str(), field.value.as_str()))
            .collect();
        assert_eq!(rows, [("q", "a b"), ("empty", "")]);
        assert_eq!(headers(&form), ["X-Mine"], "the type comes from the form");

        let file = capture("image/png", &[0xFF, 0x00]).to_request("c").unwrap();
        assert_eq!(file.body_type, BodyType::Binary);
        assert_eq!(file.binary_file.file_data.as_deref(), Some("/wA="));
    }

    #[test]
    fn tunnels_and_unknown_methods_have_no_request() {
        let mut call = capture("", b"");
        assert_eq!(call.to_request("c").unwrap().body_type, BodyType::None);
        call.tunnel = true;
        assert!(call.to_request("c").is_none());
        call.tunnel = false;
        call.method = "PROPFIND".into();
        assert!(call.to_request("c").is_none());
    }
}
