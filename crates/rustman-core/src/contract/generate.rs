//! A value for a schema, for a mock to answer with. The same schema always
//! gives the same value.

use serde_json::{Map, Number, Value, json};

use super::Contract;

const MAX_DEPTH: usize = 8;
/// Values one body may be made of, whatever its schema asks for.
const MAX_VALUES: usize = 5_000;
const MAX_ITEMS: u64 = 100;
const MAX_TEXT: u64 = 10_000;

pub(super) struct Generator<'a> {
    contract: &'a Contract,
    /// Takes `example` and `default` values from the schema.
    uses_examples: bool,
    open_references: Vec<String>,
    values_left: usize,
}

impl<'a> Generator<'a> {
    pub(super) fn new(contract: &'a Contract, uses_examples: bool) -> Self {
        Self {
            contract,
            uses_examples,
            open_references: Vec::new(),
            values_left: MAX_VALUES,
        }
    }

    pub(super) fn body(&mut self, schema: &Value) -> Value {
        self.value(schema, 0).unwrap_or(Value::Null)
    }

    /// `None` where the schema contains itself, or is nested too deeply.
    fn value(&mut self, schema: &Value, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH || self.values_left == 0 {
            return None;
        }
        self.values_left -= 1;
        let Some(map) = schema.as_object() else {
            return Some(json!({}));
        };
        if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
            return self.referenced(reference, depth);
        }
        if let Some(value) = self.stated(map) {
            return Some(value);
        }
        if let Some(parts) = map.get("allOf").and_then(Value::as_array) {
            let merged = self.merged(map, parts);
            return self.value(&Value::Object(merged), depth + 1);
        }
        for key in ["oneOf", "anyOf"] {
            if let Some(options) = map.get(key).and_then(Value::as_array) {
                return self.one_of(map, key, options, depth);
            }
        }
        match kind_of(map) {
            "object" => self.object(map, depth),
            "array" => self.array(map, depth),
            "string" => Some(Value::String(text(map))),
            "integer" => Some(integer(map)),
            "number" => Some(number(map)),
            "boolean" => Some(Value::Bool(true)),
            "null" => Some(Value::Null),
            _ => Some(json!({})),
        }
    }

    fn referenced(&mut self, reference: &str, depth: usize) -> Option<Value> {
        if self.open_references.iter().any(|open| open == reference) {
            return None;
        }
        let contract = self.contract;
        let target = contract.doc.pointer(reference.strip_prefix('#')?)?;
        self.open_references.push(reference.to_owned());
        let value = self.value(target, depth + 1);
        self.open_references.pop();
        value
    }

    /// The value the schema itself names.
    fn stated(&self, map: &Map<String, Value>) -> Option<Value> {
        if let Some(value) = map.get("const") {
            return Some(value.clone());
        }
        if self.uses_examples {
            let first = |key: &str| map.get(key).and_then(Value::as_array)?.first();
            let stated = map
                .get("example")
                .or_else(|| first("examples"))
                .or_else(|| map.get("default"));
            if let Some(value) = stated {
                return Some(value.clone());
            }
        }
        map.get("enum")
            .and_then(Value::as_array)?
            .iter()
            .find(|value| !value.is_null())
            .cloned()
    }

    /// The schema with every `allOf` part folded into it.
    fn merged(&mut self, map: &Map<String, Value>, parts: &[Value]) -> Map<String, Value> {
        let mut merged = map.clone();
        merged.remove("allOf");
        for part in parts {
            if self.values_left == 0 {
                break;
            }
            self.values_left -= 1;
            let Some(part) = self.contract.resolve(part).as_object() else {
                continue;
            };
            for (key, value) in part {
                match (merged.get_mut(key), value) {
                    (Some(Value::Object(into)), Value::Object(from)) => {
                        for (name, property) in from {
                            into.entry(name.clone()).or_insert_with(|| property.clone());
                        }
                    }
                    (Some(Value::Array(into)), Value::Array(from))
                        if matches!(key.as_str(), "required" | "allOf") =>
                    {
                        into.extend(from.iter().cloned());
                    }
                    (Some(_), _) => {}
                    (None, _) => {
                        merged.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        merged
    }

    /// The first option that has a value, `null` only when nothing else does.
    fn one_of(
        &mut self,
        map: &Map<String, Value>,
        key: &str,
        options: &[Value],
        depth: usize,
    ) -> Option<Value> {
        let mut rest = map.clone();
        rest.remove(key);
        let mut takes_null = false;
        for option in options {
            let option = if kind_of(&rest) == "object" && !rest.is_empty() {
                Value::Object(self.merged(&rest, std::slice::from_ref(option)))
            } else {
                option.clone()
            };
            match self.value(&option, depth + 1) {
                Some(Value::Null) => takes_null = true,
                Some(value) => return Some(value),
                None => {}
            }
        }
        takes_null.then_some(Value::Null)
    }

    fn object(&mut self, map: &Map<String, Value>, depth: usize) -> Option<Value> {
        let required: Vec<&str> = map
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let mut object = Map::new();
        let properties = map.get("properties").and_then(Value::as_object);
        for (name, schema) in properties.into_iter().flatten() {
            let is_required = required.contains(&name.as_str());
            let is_write_only = schema.get("writeOnly") == Some(&Value::Bool(true));
            if is_write_only && !is_required {
                continue;
            }
            match self.value(schema, depth + 1) {
                Some(value) => {
                    object.insert(name.clone(), value);
                }
                None if is_required => return None,
                None => {}
            }
        }
        let others = map
            .get("additionalProperties")
            .filter(|schema| schema.is_object());
        for name in required {
            if !object.contains_key(name) {
                let value = others
                    .and_then(|schema| self.value(schema, depth + 1))
                    .unwrap_or_else(|| json!({}));
                object.insert(name.to_owned(), value);
            }
        }
        if object.is_empty()
            && let Some(value) = others.and_then(|schema| self.value(schema, depth + 1))
        {
            object.insert("key".to_owned(), value);
        }
        Some(Value::Object(object))
    }

    fn array(&mut self, map: &Map<String, Value>, depth: usize) -> Option<Value> {
        let least = map.get("minItems").and_then(Value::as_u64).unwrap_or(0);
        let most = map
            .get("maxItems")
            .and_then(Value::as_u64)
            .unwrap_or(u64::MAX);
        let mut items = Vec::new();
        let fixed = map.get("prefixItems").and_then(Value::as_array);
        for schema in fixed.into_iter().flatten() {
            items.push(self.value(schema, depth + 1)?);
        }
        let any = json!({});
        let schema = map.get("items").unwrap_or(&any);
        if schema.is_boolean() || (fixed.is_some() && least <= items.len() as u64) {
            return Some(Value::Array(items));
        }
        let count = least.max(1).min(most).min(MAX_ITEMS);
        let is_unique = map.get("uniqueItems") == Some(&Value::Bool(true));
        let choices = self
            .contract
            .resolve(schema)
            .get("enum")
            .and_then(Value::as_array);
        for index in items.len() as u64..count {
            let value = match choices.filter(|_| is_unique) {
                Some(choices) => usize::try_from(index)
                    .ok()
                    .and_then(|index| choices.get(index))
                    .cloned(),
                None => self.value(schema, depth + 1),
            };
            match value {
                Some(value) if is_unique && choices.is_none() => items.push(varied(value, index)),
                Some(value) => items.push(value),
                None if least == 0 => break,
                None => return None,
            }
        }
        Some(Value::Array(items))
    }
}

fn kind_of(map: &Map<String, Value>) -> &str {
    let named = match map.get("type") {
        Some(Value::String(kind)) => Some(kind.as_str()),
        Some(Value::Array(kinds)) => {
            let kinds = || kinds.iter().filter_map(Value::as_str);
            kinds().find(|kind| *kind != "null").or(kinds().next())
        }
        _ => None,
    };
    let has = |keys: &[&str]| keys.iter().any(|key| map.contains_key(*key));
    named.unwrap_or_else(|| {
        if has(&["items", "prefixItems", "minItems"]) {
            "array"
        } else if has(&["minLength", "maxLength", "pattern", "format"]) {
            "string"
        } else if has(&["minimum", "maximum", "multipleOf"]) {
            "number"
        } else {
            "object"
        }
    })
}

fn varied(value: Value, index: u64) -> Value {
    match value {
        Value::Number(number) => match number.as_i64() {
            Some(whole) => json!(whole.saturating_add(i64::try_from(index).unwrap_or(0))),
            None => Value::Number(number),
        },
        Value::String(text) if index > 0 => Value::String(format!("{text}{index}")),
        other => other,
    }
}

fn text(map: &Map<String, Value>) -> String {
    let known = match map.get("format").and_then(Value::as_str) {
        Some("date-time") => Some("2024-01-01T12:00:00Z"),
        Some("date") => Some("2024-01-01"),
        Some("time") => Some("12:00:00Z"),
        Some("duration") => Some("PT1H"),
        Some("uuid") => Some("3fa85f64-5717-4562-b3fc-2c963f66afa6"),
        Some("email" | "idn-email") => Some("user@example.com"),
        Some("uri" | "url" | "iri") => Some("https://example.com/"),
        Some("uri-reference" | "iri-reference" | "json-pointer") => Some("/path"),
        Some("hostname" | "idn-hostname") => Some("example.com"),
        Some("ipv4") => Some("192.0.2.1"),
        Some("ipv6") => Some("2001:db8::1"),
        Some("byte") => Some("c3RyaW5n"),
        _ => None,
    };
    if let Some(known) = known {
        return known.to_owned();
    }
    let limit = |key: &str| map.get(key).and_then(Value::as_u64);
    let most = limit("maxLength").unwrap_or(MAX_TEXT).min(MAX_TEXT);
    let least = limit("minLength").unwrap_or(0).min(MAX_TEXT);
    let length = usize::try_from(least.max(6).min(most.max(least))).unwrap_or(6);
    "string".chars().cycle().take(length).collect()
}

/// A limit, and whether the limit itself is left out.
type Bound = (f64, bool);

/// The lowest and highest value allowed.
fn bounds(map: &Map<String, Value>) -> (Option<Bound>, Option<Bound>) {
    let bound = |inclusive: &str, exclusive: &str| {
        map.get(exclusive)
            .and_then(Value::as_f64)
            .map(|limit| (limit, true))
            .or_else(|| map.get(inclusive)?.as_f64().map(|limit| (limit, false)))
    };
    (
        bound("minimum", "exclusiveMinimum"),
        bound("maximum", "exclusiveMaximum"),
    )
}

#[allow(clippy::cast_possible_truncation)]
fn integer(map: &Map<String, Value>) -> Value {
    let (low, high) = bounds(map);
    let low = low.map(|(limit, excluded)| {
        let first = limit.ceil();
        if excluded && first <= limit {
            first + 1.0
        } else {
            first
        }
    });
    let high = high.map(|(limit, excluded)| {
        let last = limit.floor();
        if excluded && last >= limit {
            last - 1.0
        } else {
            last
        }
    });
    let value = low.unwrap_or_else(|| high.map_or(1.0, |high| high.min(1.0)));
    json!(aligned(map, value) as i64)
}

fn number(map: &Map<String, Value>) -> Value {
    let value = match bounds(map) {
        (Some((low, true)), Some((high, _))) => f64::midpoint(low, high),
        (Some((low, true)), None) => low + 1.0,
        (Some((low, false)), _) => low,
        (None, Some((high, excluded))) if high <= 1.5 => {
            if excluded {
                high - 1.0
            } else {
                high
            }
        }
        _ => 1.5,
    };
    Number::from_f64(aligned(map, value)).map_or(json!(1), Value::Number)
}

/// The next multiple of `multipleOf`, when there is one.
fn aligned(map: &Map<String, Value>, value: f64) -> f64 {
    match map.get("multipleOf").and_then(Value::as_f64) {
        Some(step) if step > 0.0 => (value / step).ceil() * step,
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::api_spec::SpecFormat;

    fn made(schemas: &Value, schema: &Value) -> Value {
        let contract = Contract::new(
            SpecFormat::OpenApi3,
            json!({ "openapi": "3.0.0", "paths": {}, "components": { "schemas": schemas } }),
        );
        let value = Generator::new(&contract, false).body(schema);
        let errors = crate::schema::validate(&contract.schema_root(schema), &value);
        assert!(errors.is_empty(), "{value} for {schema}: {errors:?}");
        value
    }

    #[test]
    fn every_kind_of_schema_gets_a_value_that_validates() {
        for schema in [
            json!({"type": "integer", "minimum": 5, "multipleOf": 4}),
            json!({"type": "integer", "exclusiveMinimum": 5}),
            json!({"type": "integer", "maximum": -3}),
            json!({"type": "number", "exclusiveMinimum": 0, "maximum": 0.5}),
            json!({"type": "number", "exclusiveMaximum": 0}),
            json!({"type": "string", "minLength": 9}),
            json!({"type": "string", "maxLength": 2}),
            json!({"type": "string", "format": "date-time"}),
            json!({"type": "string", "format": "uuid"}),
            json!({"type": "string", "enum": ["b", "a"]}),
            json!({"type": ["null", "boolean"]}),
            json!({"type": "array", "items": {"type": "string"}, "minItems": 3, "uniqueItems": true}),
            json!({"type": "array", "items": {"enum": ["x", "y"]}, "minItems": 2, "uniqueItems": true}),
            json!({"type": "array", "maxItems": 0}),
            json!({"type": "array", "prefixItems": [{"type": "integer"}, {"type": "string"}]}),
            json!({"type": "object", "required": ["a"], "additionalProperties": {"type": "integer"}}),
            json!({"oneOf": [{"type": "integer"}, {"type": "string"}]}),
            json!({"const": 7}),
            json!({}),
        ] {
            made(&json!({}), &schema);
        }
    }

    #[test]
    fn combined_and_recursive_schemas_end() {
        let schemas = json!({
            "Base": {"type": "object", "required": ["id"], "properties": {"id": {"type": "integer"}}},
            "Node": {
                "allOf": [{"$ref": "#/components/schemas/Base"}],
                "properties": {
                    "children": {"type": "array", "items": {"$ref": "#/components/schemas/Node"}},
                    "parent": {"anyOf": [{"$ref": "#/components/schemas/Node"}, {"type": "null"}]},
                    "secret": {"type": "string", "writeOnly": true}
                },
                "required": ["parent"]
            }
        });
        let node = made(&schemas, &json!({"$ref": "#/components/schemas/Node"}));
        assert_eq!(node, json!({"id": 1, "children": [], "parent": null}));
    }

    #[test]
    fn a_wide_schema_stops_at_the_value_limit() {
        let mut schema = json!({"type": "string"});
        for _ in 0..6 {
            schema = json!({"type": "array", "minItems": 100, "items": schema});
        }
        let contract = Contract::new(SpecFormat::OpenApi3, json!({ "paths": {} }));
        let text = Generator::new(&contract, true).body(&schema).to_string();
        assert!(text.len() < 200_000);
    }
}
