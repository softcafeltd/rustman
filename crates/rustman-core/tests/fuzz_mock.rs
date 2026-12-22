//! The route matcher takes any URL a user saved and any path a caller
//! sends: it must not panic, and a request must match its own path. Seeded;
//! `RUSTMAN_FUZZ_CASES` scales the case count.

use rustman_core::domain::collection::SavedRequest;
use rustman_core::example::SavedExample;
use rustman_core::mock::{Incoming, MockEngine, MockOptions, RouteTable, Routed};

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let value = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16;
        usize::try_from(value % n as u64).expect("below n")
    }

    fn text(&mut self, pieces: &[&str], most: usize) -> String {
        (0..self.below(most + 1))
            .map(|_| pieces[self.below(pieces.len())])
            .collect()
    }
}

fn cases() -> usize {
    std::env::var("RUSTMAN_FUZZ_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(20_000)
}

#[test]
fn any_url_and_any_path_are_matched_without_panicking() {
    const PIECES: &[&str] = &[
        "/", "//", "{{", "}}", "{", "}", ":", "?", "#", "%", "%2F", "%C3", "é", "漢", "a", "b-",
        "://", "http", " ", "\u{0}", "\\", "$", "..", "{{id}}", ":id", "{x}",
    ];
    let mut rng = Rng(0x51ED_270B_9F3C_A11D);
    for _ in 0..cases() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.url = rng.text(PIECES, 12);
        let options = MockOptions {
            base_path: rng.text(PIECES, 3),
            ..MockOptions::default()
        };
        let call = Incoming {
            method: "GET".into(),
            path: rng.text(PIECES, 12),
            ..Incoming::default()
        };
        let _ = MockEngine::new(&[request], options).answer(&call, 7);
    }
}

#[test]
fn any_template_and_any_call_render_without_panicking() {
    const PIECES: &[&str] = &[
        "{{", "}}", "{", "}", "\"", "\\", "request.", "path.", "query.", "body", "body.", "$.",
        "[0]", "[", "header.", "$guid", "a", "é", ":", ",", " ", "[?(@.a)]", "..", "*",
    ];
    let mut rng = Rng(0x7E3A_91C4_22D0_F00D);
    for _ in 0..cases() {
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.url = "{{base}}/{{a}}".into();
        let body = rng.text(PIECES, 14);
        let example = SavedExample::from_parts("e", 200, "", &[], &body, 0).unwrap();
        request.examples = vec![example];
        let call = Incoming {
            method: "GET".into(),
            path: "/a".into(),
            body: rng.text(PIECES, 10).into_bytes(),
            ..Incoming::default()
        };
        let _ = MockEngine::new(&[request], MockOptions::default()).answer(&call, 0);
    }
}

fn schema(rng: &mut Rng, depth: usize) -> serde_json::Value {
    use serde_json::json;
    let numbers = [0.0, -1.0, 0.5, 1e18, -1e300, 1e300, 100.0, 7.0];
    let kinds = [
        "object", "array", "string", "integer", "number", "boolean", "null", "odd",
    ];
    let mut map = serde_json::Map::new();
    if rng.below(4) > 0 {
        map.insert("type".into(), json!(kinds[rng.below(kinds.len())]));
    }
    for key in [
        "minimum",
        "maximum",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "multipleOf",
        "minItems",
        "maxItems",
        "minLength",
        "maxLength",
    ] {
        if rng.below(6) == 0 {
            // jsonschema 0.64 overflows in debug builds on a multipleOf
            // that is not positive, which no valid schema has.
            let number = match numbers[rng.below(numbers.len())] {
                number if key == "multipleOf" && number <= 0.0 => 2.0,
                number => number,
            };
            let whole = u64::MAX >> rng.below(64);
            map.insert(
                key.into(),
                if rng.below(2) == 0 {
                    json!(number)
                } else {
                    json!(whole)
                },
            );
        }
    }
    if rng.below(5) == 0 {
        map.insert("$ref".into(), json!("#/components/schemas/Self"));
    }
    if rng.below(8) == 0 {
        map.insert("enum".into(), json!([null, 1, "a"]));
    }
    if rng.below(4) == 0 {
        map.insert("uniqueItems".into(), json!(true));
    }
    if depth > 0 {
        for key in ["items", "additionalProperties"] {
            if rng.below(3) == 0 {
                map.insert(key.into(), schema(rng, depth - 1));
            }
        }
        for key in ["allOf", "anyOf", "oneOf", "prefixItems"] {
            if rng.below(6) == 0 {
                let parts = [schema(rng, depth - 1), schema(rng, depth - 1)];
                map.insert(key.into(), json!(parts));
            }
        }
        if rng.below(2) == 0 {
            let properties = json!({ "a": schema(rng, depth - 1), "b": schema(rng, depth - 1) });
            map.insert("properties".into(), properties);
            map.insert("required".into(), json!(["a", "c", 1]));
        }
    }
    serde_json::Value::Object(map)
}

#[test]
fn any_schema_gives_an_answer_without_panicking() {
    use rustman_core::contract::Contract;
    use rustman_core::domain::api_spec::SpecFormat;
    use serde_json::json;

    let mut rng = Rng(0xA11C_E5ED_0DD5_1234);
    for _ in 0..cases() / 10 {
        let doc = json!({
            "openapi": "3.0.0",
            "components": {"schemas": {"Self": schema(&mut rng, 2)}},
            "paths": {"/a/{id}": {"get": {
                "parameters": [{"name": "id", "in": "path", "schema": schema(&mut rng, 1)}],
                "requestBody": {"content": {"application/json": {"schema": schema(&mut rng, 1)}}},
                "responses": {"200": {"content": {"application/json": {"schema": schema(&mut rng, 3)}}}}
            }}}
        });
        let contract = Contract::new(SpecFormat::OpenApi3, doc);
        assert!(contract.answer("GET", "/a/1", None).is_some());
        let call = Incoming {
            method: "GET".into(),
            path: "/a/1".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: b"{\"a\":1}".to_vec(),
            ..Incoming::default()
        };
        let _ = contract.request_problems(&call, "/a/1");
    }
}

#[test]
fn a_literal_path_always_matches_itself() {
    const PIECES: &[&str] = &["a", "b", "-", "_", ".", "~", "%20", "%C3%A9", "0", "/"];
    let mut rng = Rng(0x0DDB_1A5E_5BAD_5EED);
    for _ in 0..cases() {
        let path = format!("/{}", rng.text(PIECES, 10));
        let mut request = SavedRequest::new_in("c".into(), "r".into());
        request.url = format!("{{{{base}}}}{path}");
        let table = RouteTable::new(&[request], &MockOptions::default());
        let call = Incoming {
            method: "GET".into(),
            path: path.clone(),
            ..Incoming::default()
        };
        assert!(matches!(table.route(&call), Routed::To { .. }), "{path}");
    }
}
