use std::net::TcpListener;

use rustman_core::schema::validate;
use serde_json::{Value, json};

struct Case {
    group: &'static str,
    schema: Value,
    data: Value,
    valid: bool,
}

fn case(group: &'static str, schema: Value, data: Value, valid: bool) -> Case {
    Case {
        group,
        schema,
        data,
        valid,
    }
}

#[allow(clippy::too_many_lines)]
fn cases() -> Vec<Case> {
    let draft = "https://json-schema.org/draft/2020-12/schema";
    vec![
        case(
            "type",
            json!({"$schema": draft, "type": "integer"}),
            json!(1),
            true,
        ),
        case(
            "type",
            json!({"$schema": draft, "type": "integer"}),
            json!(1.0),
            true,
        ),
        case(
            "type",
            json!({"$schema": draft, "type": "integer"}),
            json!("1"),
            false,
        ),
        case(
            "type",
            json!({"$schema": draft, "type": ["string", "null"]}),
            json!(null),
            true,
        ),
        case(
            "type",
            json!({"$schema": draft, "type": ["string", "null"]}),
            json!(1),
            false,
        ),
        case(
            "enum",
            json!({"$schema": draft, "enum": [1, "a", null]}),
            json!("a"),
            true,
        ),
        case(
            "enum",
            json!({"$schema": draft, "enum": [1, "a", null]}),
            json!(2),
            false,
        ),
        case(
            "const",
            json!({"$schema": draft, "const": {"a": [1]}}),
            json!({"a": [1]}),
            true,
        ),
        case(
            "const",
            json!({"$schema": draft, "const": {"a": [1]}}),
            json!({"a": [2]}),
            false,
        ),
        case(
            "required",
            json!({"$schema": draft, "required": ["id"]}),
            json!({"id": 1}),
            true,
        ),
        case(
            "required",
            json!({"$schema": draft, "required": ["id"]}),
            json!({}),
            false,
        ),
        case(
            "required",
            json!({"$schema": draft, "required": ["id"]}),
            json!([]),
            true,
        ),
        case(
            "properties",
            json!({"$schema": draft, "properties": {"n": {"type": "number"}}}),
            json!({"n": "x"}),
            false,
        ),
        case(
            "additionalProperties",
            json!({"$schema": draft, "properties": {"a": {}}, "additionalProperties": false}),
            json!({"a": 1, "b": 2}),
            false,
        ),
        case(
            "additionalProperties",
            json!({"$schema": draft, "properties": {"a": {}}, "additionalProperties": false}),
            json!({"a": 1}),
            true,
        ),
        case(
            "patternProperties",
            json!({"$schema": draft, "patternProperties": {"^x-": {"type": "string"}}}),
            json!({"x-a": 1}),
            false,
        ),
        case(
            "items",
            json!({"$schema": draft, "items": {"type": "integer"}}),
            json!([1, 2]),
            true,
        ),
        case(
            "items",
            json!({"$schema": draft, "items": {"type": "integer"}}),
            json!([1, "2"]),
            false,
        ),
        case(
            "prefixItems",
            json!({"$schema": draft, "prefixItems": [{"type": "integer"}, {"type": "string"}]}),
            json!([1, "a", true]),
            true,
        ),
        case(
            "prefixItems",
            json!({"$schema": draft, "prefixItems": [{"type": "integer"}, {"type": "string"}]}),
            json!(["a", 1]),
            false,
        ),
        case(
            "minItems",
            json!({"$schema": draft, "minItems": 2}),
            json!([1]),
            false,
        ),
        case(
            "maxItems",
            json!({"$schema": draft, "maxItems": 1}),
            json!([1, 2]),
            false,
        ),
        case(
            "uniqueItems",
            json!({"$schema": draft, "uniqueItems": true}),
            json!([1, 1]),
            false,
        ),
        case(
            "uniqueItems",
            json!({"$schema": draft, "uniqueItems": true}),
            json!([1, "1"]),
            true,
        ),
        case(
            "contains",
            json!({"$schema": draft, "contains": {"const": 5}}),
            json!([1, 5]),
            true,
        ),
        case(
            "contains",
            json!({"$schema": draft, "contains": {"const": 5}}),
            json!([1, 2]),
            false,
        ),
        case(
            "minimum",
            json!({"$schema": draft, "minimum": 1.5}),
            json!(1.5),
            true,
        ),
        case(
            "minimum",
            json!({"$schema": draft, "minimum": 1.5}),
            json!(1),
            false,
        ),
        case(
            "exclusiveMaximum",
            json!({"$schema": draft, "exclusiveMaximum": 3}),
            json!(3),
            false,
        ),
        case(
            "multipleOf",
            json!({"$schema": draft, "multipleOf": 2}),
            json!(7),
            false,
        ),
        case(
            "multipleOf",
            json!({"$schema": draft, "multipleOf": 2}),
            json!(8),
            true,
        ),
        case(
            "minLength",
            json!({"$schema": draft, "minLength": 2}),
            json!("日本"),
            true,
        ),
        case(
            "minLength",
            json!({"$schema": draft, "minLength": 3}),
            json!("日本"),
            false,
        ),
        case(
            "pattern",
            json!({"$schema": draft, "pattern": "^a+$"}),
            json!("aaa"),
            true,
        ),
        case(
            "pattern",
            json!({"$schema": draft, "pattern": "^a+$"}),
            json!("ab"),
            false,
        ),
        case(
            "allOf",
            json!({"$schema": draft, "allOf": [{"minimum": 1}, {"maximum": 3}]}),
            json!(5),
            false,
        ),
        case(
            "anyOf",
            json!({"$schema": draft, "anyOf": [{"type": "string"}, {"minimum": 3}]}),
            json!(4),
            true,
        ),
        case(
            "anyOf",
            json!({"$schema": draft, "anyOf": [{"type": "string"}, {"minimum": 3}]}),
            json!(1),
            false,
        ),
        case(
            "oneOf",
            json!({"$schema": draft, "oneOf": [{"minimum": 1}, {"minimum": 2}]}),
            json!(5),
            false,
        ),
        case(
            "oneOf",
            json!({"$schema": draft, "oneOf": [{"minimum": 1}, {"maximum": 0}]}),
            json!(5),
            true,
        ),
        case(
            "not",
            json!({"$schema": draft, "not": {"type": "null"}}),
            json!(null),
            false,
        ),
        case(
            "if-then-else",
            json!({"$schema": draft, "if": {"properties": {"k": {"const": 1}}}, "then": {"required": ["a"]}, "else": {"required": ["b"]}}),
            json!({"k": 1, "a": 1}),
            true,
        ),
        case(
            "if-then-else",
            json!({"$schema": draft, "if": {"properties": {"k": {"const": 1}}}, "then": {"required": ["a"]}, "else": {"required": ["b"]}}),
            json!({"k": 2, "a": 1}),
            false,
        ),
        case(
            "dependentRequired",
            json!({"$schema": draft, "dependentRequired": {"a": ["b"]}}),
            json!({"a": 1}),
            false,
        ),
        case(
            "$defs and $ref",
            json!({"$schema": draft, "$defs": {"pos": {"type": "integer", "minimum": 1}}, "properties": {"n": {"$ref": "#/$defs/pos"}}}),
            json!({"n": 0}),
            false,
        ),
        case(
            "$defs and $ref",
            json!({"$schema": draft, "$defs": {"pos": {"type": "integer", "minimum": 1}}, "properties": {"n": {"$ref": "#/$defs/pos"}}}),
            json!({"n": 4}),
            true,
        ),
        case(
            "recursive $ref",
            json!({"$schema": draft, "$ref": "#/$defs/node", "$defs": {"node": {"type": "object", "properties": {"next": {"$ref": "#/$defs/node"}}}}}),
            json!({"next": {"next": {"next": 1}}}),
            false,
        ),
        case("boolean schema", json!(true), json!({"any": "thing"}), true),
        case("boolean schema", json!(false), json!(1), false),
    ]
}

#[test]
fn the_draft_2020_12_subset_gives_the_expected_verdicts() {
    for (index, case) in cases().iter().enumerate() {
        let errors = validate(&case.schema, &case.data);
        assert_eq!(
            errors.is_empty(),
            case.valid,
            "case {index} ({}): schema {} data {} gave {errors:?}",
            case.group,
            case.schema,
            case.data
        );
    }
}

#[test]
fn a_remote_ref_is_one_error_and_nothing_connects() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let schema =
        json!({"properties": {"n": {"$ref": format!("http://127.0.0.1:{port}/schema.json")}}});

    let errors = validate(&schema, &json!({"n": 1}));

    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
