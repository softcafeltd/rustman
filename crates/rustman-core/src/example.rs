use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::response::HttpResponse;
use crate::secrets::{CREDENTIAL_HEADERS, is_secret_value};

pub const MAX_EXAMPLE_BYTES: usize = 1_000_000;
pub const MAX_EXAMPLES_PER_REQUEST: usize = 20;

const DROPPED_HEADERS: [&str; 3] = ["set-cookie", "authorization", "proxy-authorization"];
const SECRET_KEY_PARTS: [&str; 7] = [
    "token",
    "secret",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "authorization",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedExample {
    pub id: String,
    pub name: String,
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub saved_at: i64,
    #[serde(default, skip_serializing_if = "ExampleMock::is_default")]
    pub mock: ExampleMock,
}

/// How a mock uses an example.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExampleMock {
    /// Answers only calls whose body matches, before the examples without a
    /// condition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<BodyMatch>,
    /// Sent instead of the example's own status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
}

impl ExampleMock {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A JSON body whose first value at the `JSONPath` in `path` reads as `equals`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodyMatch {
    pub path: String,
    pub equals: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExampleError {
    #[error("a binary body cannot be saved as an example")]
    Binary,
    #[error("the body was cut off while it was received, so it cannot be saved as an example")]
    Truncated,
    #[error("the body is larger than {} KB", MAX_EXAMPLE_BYTES / 1000)]
    TooLarge,
    #[error("a request keeps at most {MAX_EXAMPLES_PER_REQUEST} examples; delete one first")]
    TooMany,
}

impl SavedExample {
    pub fn from_response(
        response: &HttpResponse,
        name: &str,
        saved_at: i64,
    ) -> Result<Self, ExampleError> {
        if response.is_binary {
            return Err(ExampleError::Binary);
        }
        if response.body_stored {
            return Err(ExampleError::Truncated);
        }
        let mut headers: Vec<(String, String)> = response
            .headers
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        headers.sort();
        Self::from_parts(
            name,
            response.status,
            &response.status_text,
            &headers,
            &response.body,
            saved_at,
        )
    }

    pub fn from_parts(
        name: &str,
        status: u16,
        status_text: &str,
        headers: &[(String, String)],
        body: &str,
        saved_at: i64,
    ) -> Result<Self, ExampleError> {
        if body.len() > MAX_EXAMPLE_BYTES {
            return Err(ExampleError::TooLarge);
        }
        Ok(Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.trim().to_owned(),
            status,
            status_text: status_text.to_owned(),
            headers: headers
                .iter()
                .filter_map(|(key, value)| scrub_header(key, value))
                .collect(),
            body: scrub_body(body),
            saved_at,
            mock: ExampleMock::default(),
        })
    }

    pub fn into_response(self) -> HttpResponse {
        HttpResponse {
            status: self.status,
            status_text: self.status_text,
            headers: self.headers.into_iter().collect(),
            body_size: self.body.len(),
            body: self.body,
            ..HttpResponse::default()
        }
    }

    pub fn to_response(&self) -> HttpResponse {
        self.clone().into_response()
    }
}

pub fn push_example(
    examples: &mut Vec<SavedExample>,
    example: SavedExample,
) -> Result<(), ExampleError> {
    if examples.len() >= MAX_EXAMPLES_PER_REQUEST {
        return Err(ExampleError::TooMany);
    }
    examples.push(example);
    Ok(())
}

fn scrub_header(key: &str, value: &str) -> Option<(String, String)> {
    if DROPPED_HEADERS
        .iter()
        .any(|name| key.eq_ignore_ascii_case(name))
    {
        return None;
    }
    let credential = CREDENTIAL_HEADERS
        .iter()
        .any(|name| key.eq_ignore_ascii_case(name));
    let value = if credential && is_secret_value(value) {
        String::new()
    } else {
        value.to_owned()
    };
    Some((key.to_owned(), value))
}

pub fn scrub_body(body: &str) -> String {
    let text = match serde_json::from_str::<Value>(body) {
        Ok(mut json) => {
            if blank_secret_fields(&mut json) {
                serde_json::to_string_pretty(&json).unwrap_or_else(|_| body.to_owned())
            } else {
                body.to_owned()
            }
        }
        Err(_) => body.to_owned(),
    };
    blank_bearer_tokens(&text)
}

fn blank_secret_fields(value: &mut Value) -> bool {
    match value {
        Value::Object(map) => {
            let mut changed = false;
            for (key, field) in map.iter_mut() {
                let lower = key.to_ascii_lowercase();
                let secret_key = SECRET_KEY_PARTS.iter().any(|part| lower.contains(part));
                match field {
                    Value::String(text) if secret_key && is_secret_value(text) => {
                        text.clear();
                        changed = true;
                    }
                    other => changed |= blank_secret_fields(other),
                }
            }
            changed
        }
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |changed, item| blank_secret_fields(item) | changed),
        _ => false,
    }
}

fn blank_bearer_tokens(text: &str) -> String {
    const WORD: &str = "bearer ";
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while let Some(found) = lower[cursor..].find(WORD) {
        let token_start = cursor + found + WORD.len();
        out.push_str(&text[cursor..token_start]);
        let token_len = text[token_start..]
            .find(|c: char| !is_token_char(c))
            .unwrap_or(text.len() - token_start);
        let token = &text[token_start..token_start + token_len];
        if !token.is_empty() && is_secret_value(token) {
            cursor = token_start + token_len;
        } else {
            cursor = token_start;
        }
    }
    out.push_str(&text[cursor..]);
    out
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '+' | '/' | '=' | '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(body: &str, headers: &[(&str, &str)]) -> HttpResponse {
        HttpResponse {
            status: 200,
            status_text: "OK".into(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.into(),
            body_size: body.len(),
            ..HttpResponse::default()
        }
    }

    #[test]
    fn cookies_and_authorization_never_reach_the_stored_json() {
        let live = response(
            r#"{"access_token":"abc.def.ghi","user":{"password":"hunter2","name":"Ada"},"echo":"Authorization: Bearer abc.def.ghi"}"#,
            &[
                ("Set-Cookie", "sid=topsecret"),
                ("Authorization", "Bearer abc.def.ghi"),
                ("proxy-authorization", "Basic Zm9vOmJhcg=="),
                ("X-Api-Key", "k-123"),
                ("Content-Type", "application/json"),
            ],
        );
        let example = SavedExample::from_response(&live, " Happy path ", 5).unwrap();
        let stored = serde_json::to_string(&example).unwrap();
        for leaked in ["topsecret", "abc.def.ghi", "hunter2", "Zm9vOmJhcg", "k-123"] {
            assert!(!stored.contains(leaked), "{leaked} leaked: {stored}");
        }
        assert!(stored.contains("Ada") && stored.contains("application/json"));
        assert!(
            example
                .headers
                .iter()
                .any(|(k, v)| k == "X-Api-Key" && v.is_empty())
        );
        assert_eq!(example.name, "Happy path");
    }

    #[test]
    fn placeholder_values_are_not_secrets() {
        let live = response(r#"{"token":"{{vault_token}}"}"#, &[]);
        let example = SavedExample::from_response(&live, "e", 0).unwrap();
        assert!(example.body.contains("{{vault_token}}"));
    }

    #[test]
    fn plain_text_bodies_keep_everything_but_bearer_tokens() {
        assert_eq!(scrub_body("hello world"), "hello world");
        assert_eq!(scrub_body("use Bearer abc123 now"), "use Bearer  now");
        assert_eq!(scrub_body("Bearer"), "Bearer");
        assert_eq!(scrub_body("bearer {{t}}"), "bearer {{t}}");
    }

    #[test]
    fn a_body_without_secrets_is_stored_byte_for_byte() {
        let body = "{\"b\": 1,\n \"a\": [1, 2]}";
        assert_eq!(scrub_body(body), body);
    }

    #[test]
    fn binary_truncated_and_oversized_bodies_are_refused() {
        let mut live = response("x", &[]);
        live.is_binary = true;
        assert_eq!(
            SavedExample::from_response(&live, "e", 0),
            Err(ExampleError::Binary)
        );
        let mut live = response("x", &[]);
        live.body_stored = true;
        assert_eq!(
            SavedExample::from_response(&live, "e", 0),
            Err(ExampleError::Truncated)
        );
        let live = response(&"a".repeat(MAX_EXAMPLE_BYTES + 1), &[]);
        assert_eq!(
            SavedExample::from_response(&live, "e", 0),
            Err(ExampleError::TooLarge)
        );
    }

    #[test]
    fn a_request_keeps_at_most_twenty_examples() {
        let live = response("x", &[]);
        let mut examples = Vec::new();
        for _ in 0..MAX_EXAMPLES_PER_REQUEST {
            push_example(
                &mut examples,
                SavedExample::from_response(&live, "e", 0).unwrap(),
            )
            .unwrap();
        }
        let extra = SavedExample::from_response(&live, "e", 0).unwrap();
        assert_eq!(
            push_example(&mut examples, extra),
            Err(ExampleError::TooMany)
        );
    }

    #[test]
    fn an_example_opens_as_a_response() {
        let live = response("{}", &[("Content-Type", "application/json")]);
        let back = SavedExample::from_response(&live, "e", 0)
            .unwrap()
            .into_response();
        assert_eq!(back.status, 200);
        assert_eq!(back.body, "{}");
        assert_eq!(
            back.headers.get("Content-Type").map(String::as_str),
            Some("application/json")
        );
    }
}
