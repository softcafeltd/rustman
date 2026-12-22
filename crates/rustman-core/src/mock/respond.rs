use std::time::Duration;

use serde_json::json;

use super::{Incoming, MockOptions, Route, RouteTable, Routed};
use crate::domain::collection::SavedRequest;
use crate::example::SavedExample;
use crate::text::is_json_document;

/// Call headers that pick an example by its name or its status, as Postman's
/// mock servers read them.
pub const CALLER_NAME: &str = "x-mock-response-name";
pub const CALLER_CODE: &str = "x-mock-response-code";

/// Headers of the saved response that describe how it was carried, not what
/// it said; the server sets its own.
const CARRIER_HEADERS: [&str; 9] = [
    "connection",
    "content-encoding",
    "content-length",
    "keep-alive",
    "proxy-authenticate",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

/// An answer and what it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub response: MockResponse,
    /// The request and example served; `None` for a miss.
    pub matched: Option<(String, String)>,
    pub delay: Duration,
}

/// Answers calls from the examples saved in a collection.
#[derive(Debug, Clone, Default)]
pub struct MockEngine {
    table: RouteTable,
    options: MockOptions,
}

impl MockEngine {
    pub fn new<'a>(
        requests: impl IntoIterator<Item = &'a SavedRequest>,
        options: MockOptions,
    ) -> Self {
        Self {
            table: RouteTable::new(requests, &options),
            options,
        }
    }

    pub fn table(&self) -> &RouteTable {
        &self.table
    }

    /// The answer to `call`; `random` picks its wait within the latency range.
    pub fn answer(&self, call: &Incoming, random: u64) -> Outcome {
        if self.options.cors && is_preflight(call) {
            return Outcome {
                response: preflight(call),
                matched: None,
                delay: Duration::ZERO,
            };
        }
        let (mut response, matched) = match self.table.route(call) {
            Routed::To { route, .. } => match pick(route, call) {
                Ok(example) => (
                    from_example(example),
                    Some((route.request_id.clone(), example.id.clone())),
                ),
                Err(problem) => (problem, None),
            },
            Routed::Nowhere { nearest } => (not_found(call, &nearest), None),
        };
        if self.options.cors {
            response
                .headers
                .retain(|(name, _)| !name.to_ascii_lowercase().starts_with("access-control-"));
            response.headers.extend([
                pair("access-control-allow-origin", "*"),
                pair("access-control-expose-headers", "*"),
            ]);
        }
        Outcome {
            response,
            matched,
            delay: self.options.latency.pick(random),
        }
    }
}

fn pair(name: &str, value: &str) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

fn is_preflight(call: &Incoming) -> bool {
    call.method.eq_ignore_ascii_case("OPTIONS")
        && call.header("access-control-request-method").is_some()
}

fn preflight(call: &Incoming) -> MockResponse {
    let headers = call.header("access-control-request-headers").unwrap_or("*");
    MockResponse {
        status: 204,
        headers: vec![
            pair("access-control-allow-origin", "*"),
            pair(
                "access-control-allow-methods",
                "GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS",
            ),
            pair("access-control-allow-headers", headers),
            pair("access-control-max-age", "600"),
        ],
        body: String::new(),
    }
}

/// The example `call` asks for by header, else the first successful one,
/// else the first.
fn pick<'a>(route: &'a Route, call: &Incoming) -> Result<&'a SavedExample, MockResponse> {
    let asked = |found: Option<&'a SavedExample>, what: &str| {
        found.ok_or_else(|| {
            let names: Vec<_> = route
                .examples
                .iter()
                .map(|example| json!({ "name": example.name, "status": example.status }))
                .collect();
            problem(
                404,
                &format!("“{}” has no example with {what}", route.name),
                "examples",
                names.into(),
            )
        })
    };
    if let Some(name) = call.header(CALLER_NAME) {
        let name = name.trim();
        let found = route
            .examples
            .iter()
            .find(|example| example.name.eq_ignore_ascii_case(name));
        return asked(found, &format!("the name {name}"));
    }
    if let Some(code) = call.header(CALLER_CODE) {
        let code = code.trim();
        let found = route
            .examples
            .iter()
            .find(|example| example.status.to_string() == code);
        return asked(found, &format!("the status {code}"));
    }
    route
        .examples
        .iter()
        .find(|example| (200..300).contains(&example.status))
        .or_else(|| route.examples.first())
        .ok_or_else(|| {
            problem(
                501,
                &format!("“{}” has no saved example to answer with", route.name),
                "request",
                json!(format!("{} {}", route.method, route.path)),
            )
        })
}

fn from_example(example: &SavedExample) -> MockResponse {
    let mut headers: Vec<(String, String)> = example
        .headers
        .iter()
        .filter(|(name, _)| {
            !CARRIER_HEADERS
                .iter()
                .any(|carrier| name.eq_ignore_ascii_case(carrier))
        })
        .cloned()
        .collect();
    let typed = headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
    if !typed && !example.body.is_empty() {
        let kind = if is_json_document(&example.body) {
            "application/json"
        } else {
            "text/plain; charset=utf-8"
        };
        headers.push(pair("content-type", kind));
    }
    MockResponse {
        // A 1xx is not a final answer, and 0 is an example never received.
        status: if (200..=599).contains(&example.status) {
            example.status
        } else {
            200
        },
        headers,
        body: example.body.clone(),
    }
}

fn not_found(call: &Incoming, nearest: &[&Route]) -> MockResponse {
    let nearest: Vec<_> = nearest
        .iter()
        .map(|route| json!({ "request": route.name, "method": route.method, "path": route.path }))
        .collect();
    problem(
        404,
        &format!("No request matches {} {}", call.method, call.path),
        "nearest",
        nearest.into(),
    )
}

fn problem(status: u16, error: &str, key: &str, detail: serde_json::Value) -> MockResponse {
    let mut body = json!({ "error": error });
    body[key] = detail;
    MockResponse {
        status,
        headers: vec![pair("content-type", "application/json")],
        body: body.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::request::HttpMethod;

    fn example(name: &str, status: u16, headers: &[(&str, &str)], body: &str) -> SavedExample {
        SavedExample {
            id: format!("ex-{name}"),
            name: name.into(),
            status,
            status_text: String::new(),
            headers: headers.iter().map(|(k, v)| pair(k, v)).collect(),
            body: body.into(),
            saved_at: 0,
        }
    }

    fn engine(examples: Vec<SavedExample>, options: MockOptions) -> MockEngine {
        let mut request = SavedRequest::new_in("c".into(), "Get user".into());
        request.id = "r".into();
        request.method = HttpMethod::Get;
        request.url = "{{base}}/users/{{id}}".into();
        request.examples = examples;
        MockEngine::new(&[request], options)
    }

    fn call(headers: &[(&str, &str)]) -> Incoming {
        Incoming {
            method: "GET".into(),
            path: "/users/1".into(),
            headers: headers.iter().map(|(k, v)| pair(k, v)).collect(),
            ..Incoming::default()
        }
    }

    fn served(engine: &MockEngine, headers: &[(&str, &str)]) -> Option<String> {
        engine
            .answer(&call(headers), 0)
            .matched
            .map(|(_, example)| example)
    }

    #[test]
    fn the_first_success_answers_unless_a_header_asks_for_another() {
        let engine = engine(
            vec![
                example("missing", 404, &[], "{}"),
                example("found", 200, &[], "{}"),
                example("created", 201, &[], "{}"),
            ],
            MockOptions::default(),
        );
        assert_eq!(served(&engine, &[]).as_deref(), Some("ex-found"));
        assert_eq!(
            served(&engine, &[("X-Mock-Response-Name", "Missing")]).as_deref(),
            Some("ex-missing")
        );
        assert_eq!(
            served(&engine, &[("x-mock-response-code", "201")]).as_deref(),
            Some("ex-created")
        );
        let refused = engine.answer(&call(&[("x-mock-response-code", "500")]), 0);
        assert_eq!(refused.response.status, 404);
        assert!(refused.response.body.contains("the status 500"));
    }

    #[test]
    fn only_failures_saved_answers_with_the_first_and_none_says_so() {
        let failing = engine(
            vec![example("a", 500, &[], ""), example("b", 404, &[], "")],
            MockOptions::default(),
        );
        assert_eq!(served(&failing, &[]).as_deref(), Some("ex-a"));
        let empty = engine(Vec::new(), MockOptions::default());
        assert_eq!(empty.answer(&call(&[]), 0).response.status, 501);
    }

    #[test]
    fn carrier_headers_are_dropped_and_a_missing_type_is_worked_out() {
        let engine = engine(
            vec![example(
                "a",
                200,
                &[
                    ("Content-Encoding", "gzip"),
                    ("Content-Length", "9"),
                    ("X-Kept", "1"),
                    ("Access-Control-Allow-Origin", "https://only.test"),
                ],
                r#"{"a":1}"#,
            )],
            MockOptions::default(),
        );
        assert_eq!(
            engine.answer(&call(&[]), 0).response.headers,
            [
                pair("X-Kept", "1"),
                pair("content-type", "application/json"),
                pair("access-control-allow-origin", "*"),
                pair("access-control-expose-headers", "*"),
            ]
        );
    }

    #[test]
    fn a_preflight_is_answered_only_with_cors_on() {
        let preflight = Incoming {
            method: "OPTIONS".into(),
            path: "/users/1".into(),
            headers: vec![
                pair("Access-Control-Request-Method", "POST"),
                pair("Access-Control-Request-Headers", "x-token"),
            ],
            ..Incoming::default()
        };
        let on = engine(Vec::new(), MockOptions::default()).answer(&preflight, 0);
        assert_eq!(on.response.status, 204);
        assert!(
            on.response
                .headers
                .contains(&pair("access-control-allow-headers", "x-token"))
        );
        let off = engine(
            Vec::new(),
            MockOptions {
                cors: false,
                ..MockOptions::default()
            },
        )
        .answer(&preflight, 0);
        assert_eq!(off.response.status, 404);
    }
}
