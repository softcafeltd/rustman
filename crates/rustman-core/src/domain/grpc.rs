//! Which method a gRPC request calls, where its description comes from, and
//! the status a call ends with.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where the messages and methods of a server are described.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GrpcSource {
    /// The server itself, asked through server reflection.
    #[default]
    Reflection,
    /// `.proto` files on this computer.
    Files,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrpcOptions {
    pub source: GrpcSource,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Folders `import` lines are looked up in, before each file's own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub import_paths: Vec<String>,
    /// `package.Service/Method`.
    pub method: String,
}

impl GrpcOptions {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Every text of it passed through `change`, to fill in variables.
    #[must_use]
    pub fn map_text(&self, change: impl Fn(&str) -> String) -> Self {
        Self {
            source: self.source,
            files: self.files.iter().map(|file| change(file)).collect(),
            import_paths: self.import_paths.iter().map(|path| change(path)).collect(),
            method: change(&self.method),
        }
    }
}

/// How a call ended, as the server's trailers tell.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrpcStatus {
    pub code: u16,
    /// Whether the body is the list of replies of a stream.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_stream: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trailers: Vec<(String, String)>,
}

impl GrpcStatus {
    /// The replies in `body`: those of a stream, or the only one. The error
    /// a failed call has in their place is none.
    pub fn replies(&self, body: &str) -> Vec<Value> {
        match serde_json::from_str(body) {
            Ok(Value::Array(replies)) if self.is_stream => replies,
            Ok(reply) if self.code == 0 => vec![reply],
            _ => Vec::new(),
        }
    }
}

/// The name of a status code, and the HTTP status that means the same.
const CODES: [(&str, u16); 17] = [
    ("OK", 200),
    ("CANCELLED", 499),
    ("UNKNOWN", 500),
    ("INVALID_ARGUMENT", 400),
    ("DEADLINE_EXCEEDED", 504),
    ("NOT_FOUND", 404),
    ("ALREADY_EXISTS", 409),
    ("PERMISSION_DENIED", 403),
    ("RESOURCE_EXHAUSTED", 429),
    ("FAILED_PRECONDITION", 400),
    ("ABORTED", 409),
    ("OUT_OF_RANGE", 400),
    ("UNIMPLEMENTED", 501),
    ("INTERNAL", 500),
    ("UNAVAILABLE", 503),
    ("DATA_LOSS", 500),
    ("UNAUTHENTICATED", 401),
];

fn known(code: u16) -> (&'static str, u16) {
    CODES.get(usize::from(code)).copied().unwrap_or(CODES[2])
}

pub fn code_name(code: u16) -> &'static str {
    known(code).0
}

/// What reports, retries and load tests, which know HTTP only, go by.
pub fn http_equivalent(code: u16) -> u16 {
    known(code).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_have_names_and_an_http_status() {
        assert_eq!((code_name(0), http_equivalent(0)), ("OK", 200));
        assert_eq!(code_name(4), "DEADLINE_EXCEEDED");
        assert_eq!(
            (code_name(16), http_equivalent(16)),
            ("UNAUTHENTICATED", 401)
        );
        assert_eq!((code_name(99), http_equivalent(99)), ("UNKNOWN", 500));
    }

    #[test]
    fn replies_are_told_from_errors() {
        let status = |code, is_stream| GrpcStatus {
            code,
            is_stream,
            ..GrpcStatus::default()
        };
        assert_eq!(status(0, false).replies("[1, 2]").len(), 1);
        assert_eq!(status(0, true).replies("[1, 2]").len(), 2);
        assert_eq!(status(5, true).replies("[1]").len(), 1);
        assert!(status(5, true).replies(r#"{"code": 5}"#).is_empty());
        assert!(status(5, false).replies(r#"{"code": 5}"#).is_empty());
        assert!(status(0, false).replies("cut of").is_empty());
    }

    #[test]
    fn every_text_is_mapped() {
        let options = GrpcOptions {
            source: GrpcSource::Files,
            files: vec!["x".into()],
            import_paths: vec!["x".into()],
            method: "x".into(),
        };
        let mapped = options.map_text(|_| "y".into());
        assert_eq!(mapped.source, GrpcSource::Files);
        assert_eq!(
            (mapped.files, mapped.import_paths, mapped.method),
            (vec!["y".to_owned()], vec!["y".to_owned()], "y".to_owned())
        );
    }
}
