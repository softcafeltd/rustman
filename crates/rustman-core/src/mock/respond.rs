use std::time::Duration;

use serde_json::json;

use super::template::{Call, plain, render};
use super::{Incoming, MockOptions, Route, RouteTable, Routed};
use crate::contract::ContractHandle;
use crate::domain::collection::SavedRequest;
use crate::example::{BodyMatch, SavedExample};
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
    /// The request the call matched and the example served, which is `None`
    /// when no example fits.
    pub matched: Option<(String, Option<String>)>,
    pub delay: Duration,
}

/// Answers calls from the examples saved in a collection.
#[derive(Debug, Clone, Default)]
pub struct MockEngine {
    table: RouteTable,
    options: MockOptions,
    contract: ContractHandle,
}

impl MockEngine {
    pub fn new<'a>(
        requests: impl IntoIterator<Item = &'a SavedRequest>,
        options: MockOptions,
    ) -> Self {
        Self {
            table: RouteTable::new(requests, &options),
            options,
            contract: ContractHandle::default(),
        }
    }

    /// Also answers from `contract`, as far as the options allow.
    pub fn with_contract(mut self, contract: ContractHandle) -> Self {
        self.contract = contract;
        self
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
        let (mut response, matched) = self
            .refusal(call)
            .map_or_else(|| self.respond(call), |refusal| (refusal, None));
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

    fn respond(&self, call: &Incoming) -> (MockResponse, Option<(String, Option<String>)>) {
        match self.table.route(call) {
            Routed::To { route, path } => {
                let template = Call::new(call, &path);
                match pick(route, &template) {
                    Ok(example) => (
                        from_example(example, &template),
                        Some((route.request_id.clone(), Some(example.id.clone()))),
                    ),
                    Err(problem) => (
                        self.spec_response(call).unwrap_or(problem),
                        Some((route.request_id.clone(), None)),
                    ),
                }
            }
            Routed::Nowhere { nearest } => (
                self.spec_response(call)
                    .unwrap_or_else(|| not_found(call, &nearest)),
                None,
            ),
        }
    }

    /// The path of `call` as the API spec knows it.
    fn spec_path<'a>(&self, call: &'a Incoming) -> Option<&'a str> {
        call.path
            .strip_prefix(self.options.base_prefix().as_str())
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    fn spec_response(&self, call: &Incoming) -> Option<MockResponse> {
        if !self.options.use_spec || call.header(CALLER_NAME).is_some() {
            return None;
        }
        let wanted = match call.header(CALLER_CODE) {
            Some(code) => Some(
                code.trim()
                    .parse()
                    .ok()
                    .filter(|code| (200..600).contains(code))?,
            ),
            None => None,
        };
        let answer = self
            .contract
            .get()?
            .answer(&call.method, self.spec_path(call)?, wanted)?;
        Some(MockResponse {
            status: answer.status,
            headers: answer
                .content_type
                .map(|media| pair("content-type", &media))
                .into_iter()
                .collect(),
            body: answer.body,
        })
    }

    /// The answer to a call the API spec does not allow.
    fn refusal(&self, call: &Incoming) -> Option<MockResponse> {
        if !self.options.validate {
            return None;
        }
        let problems = self
            .contract
            .get()?
            .request_problems(call, self.spec_path(call)?);
        (!problems.is_empty()).then(|| {
            problem(
                400,
                "The request does not match the API spec",
                "problems",
                problems.into(),
            )
        })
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

/// The example `call` asks for by header, else the first whose condition its
/// body meets, else the first successful one without a condition, else the
/// first without one.
fn pick<'a>(route: &'a Route, call: &Call<'_>) -> Result<&'a SavedExample, MockResponse> {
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
    if let Some(name) = call.incoming.header(CALLER_NAME) {
        let name = name.trim();
        let found = route
            .examples
            .iter()
            .find(|example| example.name.eq_ignore_ascii_case(name));
        return asked(found, &format!("the name {name}"));
    }
    if let Some(code) = call.incoming.header(CALLER_CODE) {
        let code = code.trim();
        let found = route
            .examples
            .iter()
            .find(|example| status_of(example).to_string() == code);
        return asked(found, &format!("the status {code}"));
    }
    for example in &route.examples {
        let Some(when) = condition(example) else {
            continue;
        };
        match call.body_value(&when.path) {
            Ok(Some(value)) if plain(value) == when.equals => return Ok(example),
            Ok(_) => {}
            Err(error) => return Err(broken(example, &error)),
        }
    }
    let unconditional = || {
        route
            .examples
            .iter()
            .filter(|example| condition(example).is_none())
    };
    unconditional()
        .find(|example| (200..300).contains(&status_of(example)))
        .or_else(|| unconditional().next())
        .ok_or_else(|| {
            let error = if route.examples.is_empty() {
                format!("“{}” has no saved example to answer with", route.name)
            } else {
                format!("No example of “{}” is for this body", route.name)
            };
            problem(
                501,
                &error,
                "request",
                json!(format!("{} {}", route.method, route.path)),
            )
        })
}

/// The body an example is for; one without a path yet is not a condition.
fn condition(example: &SavedExample) -> Option<&BodyMatch> {
    example
        .mock
        .when
        .as_ref()
        .filter(|when| !when.path.trim().is_empty())
}

/// A 1xx is not a final answer, and 0 is an example never received.
fn status_of(example: &SavedExample) -> u16 {
    let status = example.mock.status.unwrap_or(example.status);
    if (200..=599).contains(&status) {
        status
    } else {
        200
    }
}

fn broken(example: &SavedExample, error: &str) -> MockResponse {
    problem(
        500,
        &format!("The example “{}” can't be used: {error}", example.name),
        "example",
        json!(example.name),
    )
}

fn from_example(example: &SavedExample, call: &Call<'_>) -> MockResponse {
    fill(example, call).unwrap_or_else(|error| broken(example, &error))
}

fn fill(example: &SavedExample, call: &Call<'_>) -> Result<MockResponse, String> {
    let mut headers: Vec<(String, String)> = example
        .headers
        .iter()
        .filter(|(name, _)| {
            !CARRIER_HEADERS
                .iter()
                .any(|carrier| name.eq_ignore_ascii_case(carrier))
        })
        .map(|(name, value)| Ok((name.clone(), render(value, call, false)?)))
        .collect::<Result<_, String>>()?;
    let declared = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.to_ascii_lowercase().contains("json"));
    let is_json = declared.unwrap_or_else(|| example.body.trim_start().starts_with(['{', '[']));
    let body = render(&example.body, call, is_json)?;
    if declared.is_none() && !body.is_empty() {
        let kind = if is_json_document(&body) {
            "application/json"
        } else {
            "text/plain; charset=utf-8"
        };
        headers.push(pair("content-type", kind));
    }
    Ok(MockResponse {
        status: status_of(example),
        headers,
        body,
    })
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
    use crate::example::ExampleMock;

    fn example(name: &str, status: u16, headers: &[(&str, &str)], body: &str) -> SavedExample {
        SavedExample {
            id: format!("ex-{name}"),
            name: name.into(),
            status,
            status_text: String::new(),
            headers: headers.iter().map(|(k, v)| pair(k, v)).collect(),
            body: body.into(),
            saved_at: 0,
            mock: ExampleMock::default(),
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
            .and_then(|(_, example)| example)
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
    fn the_body_picks_an_example_before_the_unconditional_ones() {
        let when = |path: &str, equals: &str, example: SavedExample| SavedExample {
            mock: ExampleMock {
                when: Some(BodyMatch {
                    path: path.into(),
                    equals: equals.into(),
                }),
                status: None,
            },
            ..example
        };
        let admin = when("$.user.role", "admin", example("admin", 200, &[], "{}"));
        let two = when("count", "2", example("two", 200, &[], "{}"));
        let engine_with = |examples| engine(examples, MockOptions::default());
        let mocked = engine_with(vec![
            admin.clone(),
            two.clone(),
            example("plain", 200, &[], "{}"),
        ]);
        let mut call = call(&[]);
        for (body, expected) in [
            (r#"{"user":{"role":"admin"}}"#, "ex-admin"),
            (r#"{"count":2}"#, "ex-two"),
            (r#"{"count":3}"#, "ex-plain"),
            ("not json", "ex-plain"),
        ] {
            call.body = body.into();
            let (_, id) = mocked.answer(&call, 0).matched.unwrap();
            assert_eq!(id.as_deref(), Some(expected), "{body}");
        }
        let only_admin = engine_with(vec![admin]);
        assert_eq!(only_admin.answer(&call, 0).response.status, 501);
        let broken = engine_with(vec![when("$[", "x", example("bad", 200, &[], ""))]);
        assert_eq!(broken.answer(&call, 0).response.status, 500);
    }

    #[test]
    fn an_example_echoes_the_call_with_its_own_status() {
        let mut echo = example(
            "echo",
            200,
            &[("Location", "/users/{{request.path.id}}")],
            r#"{"id":{{request.path.id}},"trace":"{{$guid}}"}"#,
        );
        echo.mock.status = Some(202);
        let mocked = engine(vec![echo], MockOptions::default());
        let first = mocked.answer(&call(&[]), 0).response;
        assert_eq!(first.status, 202);
        assert_eq!(first.headers[0], pair("Location", "/users/1"));
        assert!(first.body.starts_with(r#"{"id":1,"trace":""#));
        assert!(
            first
                .headers
                .contains(&pair("content-type", "application/json"))
        );
        assert_ne!(first.body, mocked.answer(&call(&[]), 0).response.body);

        let bad = example("bad", 200, &[], "{{request.nothing}}");
        let bad = engine(vec![bad], MockOptions::default()).answer(&call(&[]), 0);
        assert_eq!(bad.response.status, 500);
        assert!(bad.response.body.contains("request.nothing"));
    }

    #[test]
    fn the_api_spec_answers_what_no_example_does_and_refuses_bad_calls() {
        let contract = || {
            ContractHandle::new(crate::contract::Contract::new(
                crate::domain::api_spec::SpecFormat::OpenApi3,
                json!({"openapi": "3.0.0", "paths": {
                    "/users/{id}": {"get": {
                        "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "integer"}}],
                        "responses": {
                            "200": {"content": {"application/json": {"example": {"from": "spec"}}}},
                            "404": {"content": {"application/json": {"example": {"gone": true}}}}
                        }
                    }}
                }}),
            ))
        };
        let options = MockOptions {
            base_path: "/v1".into(),
            validate: true,
            ..MockOptions::default()
        };
        let at = |path: &str, headers: &[(&str, &str)]| Incoming {
            path: path.into(),
            ..call(headers)
        };
        let saved = vec![example("found", 200, &[], "saved")];
        let mocked = engine(saved, options.clone()).with_contract(contract());
        let body = |call: &Incoming| mocked.answer(call, 0).response.body;
        assert_eq!(body(&at("/v1/users/1", &[])), "saved");
        let coded = at("/v1/users/1", &[("x-mock-response-code", "404")]);
        assert_eq!(body(&coded), r#"{"gone":true}"#);
        let refused = mocked.answer(&at("/v1/users/ada", &[]), 0);
        assert_eq!(refused.response.status, 400);
        assert!(refused.response.body.contains("the path parameter id"));

        let bare = engine(Vec::new(), options.clone()).with_contract(contract());
        let answered = bare.answer(&at("/v1/users/1", &[]), 0);
        assert_eq!(answered.response.body, r#"{"from":"spec"}"#);
        assert_eq!(answered.matched, Some(("r".into(), None)));
        assert_eq!(bare.answer(&at("/users/1", &[]), 0).response.status, 404);

        let off = MockOptions {
            use_spec: false,
            validate: false,
            ..options
        };
        let off = engine(Vec::new(), off).with_contract(contract());
        assert_eq!(off.answer(&at("/v1/users/1", &[]), 0).response.status, 501);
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
