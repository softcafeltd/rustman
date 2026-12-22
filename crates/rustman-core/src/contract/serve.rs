//! A contract from the server's side: answers for its operations, and what
//! is wrong with a request to one.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::generate::Generator;
use super::{Contract, MAX_REPORTED_ERRORS, is_json_media, media_matches, media_type};
use crate::domain::api_spec::SpecFormat;
use crate::mock::Incoming;
use crate::schema;
use crate::url::decode_path_segment;

/// A response the spec describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecAnswer {
    pub status: u16,
    /// `None` for a response without a body.
    pub content_type: Option<String>,
    pub body: String,
}

/// An operation and where it was found.
struct Operation<'a> {
    template: &'a str,
    item: &'a Value,
    operation: &'a Value,
}

impl Contract {
    fn operation(&self, method: &str, path: &str) -> Option<Operation<'_>> {
        let (template, item) = self.find_operation(path)?;
        let method = method.to_ascii_lowercase();
        let operation = item
            .get(&method)
            .or_else(|| item.get("get").filter(|_| method == "head"))
            .filter(|operation| operation.is_object())?;
        Some(Operation {
            template,
            item,
            operation,
        })
    }

    /// The response for a call to `path`: the one with status `wanted`, else
    /// the first successful one, filled in from the spec's own example or
    /// made from its schema. `None` when the spec has no such operation.
    pub fn answer(&self, method: &str, path: &str, wanted: Option<u16>) -> Option<SpecAnswer> {
        let found = self.operation(method, path)?;
        let (status, response) = match wanted {
            Some(status) => (status, self.find_response(found.operation, status)?.1),
            None => self.usual_response(found.operation),
        };
        let content = self.content(found.operation, response);
        let content = content
            .iter()
            .find(|content| is_json_media(&content.media))
            .or(content.first());
        Some(match content {
            None => SpecAnswer {
                status,
                content_type: None,
                body: String::new(),
            },
            Some(content) => SpecAnswer {
                status,
                body: self.body_of(content),
                content_type: Some(content.media.clone()),
            },
        })
    }

    fn usual_response<'a>(&'a self, operation: &'a Value) -> (u16, &'a Value) {
        let empty = &Value::Null;
        let Some(responses) = operation.get("responses").and_then(Value::as_object) else {
            return (200, empty);
        };
        let status_of = |code: &str| {
            let code = code.to_ascii_lowercase().replace("xx", "00");
            match code.as_str() {
                "default" => Some(200),
                code => code.parse().ok(),
            }
        };
        let mut declared: Vec<(u16, bool, &Value)> = responses
            .iter()
            .filter_map(|(code, response)| {
                let is_fallback = code.eq_ignore_ascii_case("default");
                Some((status_of(code)?, is_fallback, self.resolve(response)))
            })
            .collect();
        declared.sort_by_key(|(status, is_fallback, _)| {
            (!(200..300).contains(status), *is_fallback, *status)
        });
        declared
            .first()
            .map_or((200, empty), |(status, _, response)| (*status, *response))
    }

    fn content<'a>(&'a self, operation: &'a Value, response: &'a Value) -> Vec<Content<'a>> {
        match self.format {
            SpecFormat::OpenApi3 => response
                .get("content")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .map(|(media, entry)| {
                    let named = entry
                        .get("examples")
                        .and_then(Value::as_object)
                        .and_then(|examples| examples.values().next())
                        .and_then(|example| self.resolve(example).get("value"));
                    Content {
                        media: concrete(media),
                        example: entry.get("example").or(named),
                        schema: entry.get("schema"),
                    }
                })
                .collect(),
            SpecFormat::Swagger2 => {
                let examples = response.get("examples").and_then(Value::as_object);
                let declared = self
                    .declared_content(operation, response)
                    .unwrap_or_default();
                let mut content: Vec<Content<'a>> = declared
                    .into_iter()
                    .map(|(media, schema)| Content {
                        example: examples.and_then(|examples| examples.get(&media)),
                        media: concrete(&media),
                        schema,
                    })
                    .collect();
                if content.is_empty() {
                    content.extend(examples.into_iter().flatten().map(|(media, example)| {
                        Content {
                            media: concrete(media),
                            example: Some(example),
                            schema: None,
                        }
                    }));
                }
                content
            }
        }
    }

    fn body_of(&self, content: &Content<'_>) -> String {
        let is_json = is_json_media(&content.media);
        let value = match (content.example, content.schema) {
            (Some(example), _) => example.clone(),
            (None, Some(schema)) => self.made_from(schema),
            (None, None) => return String::new(),
        };
        match value {
            Value::String(text) if !is_json => text,
            value => value.to_string(),
        }
    }

    /// A value with the schema's own examples in it, or without them when
    /// they don't fit the schema.
    fn made_from(&self, schema: &Value) -> Value {
        let value = Generator::new(self, true).body(schema);
        if schema::validate(&self.schema_root(schema), &value).is_empty() {
            value
        } else {
            Generator::new(self, false).body(schema)
        }
    }

    /// What in `call`, sent to `path`, the spec does not allow. Empty for a
    /// call to an operation it does not have.
    pub fn request_problems(&self, call: &Incoming, path: &str) -> Vec<String> {
        let Some(found) = self.operation(&call.method, path) else {
            return Vec::new();
        };
        let path_values = path_values(found.template, path);
        let mut problems = Vec::new();
        for parameter in self.parameters(&found) {
            self.check_parameter(parameter, call, &path_values, &mut problems);
        }
        if let Some(body) = found.operation.get("requestBody") {
            self.check_request_body(self.resolve(body), call, &mut problems);
        }
        problems.truncate(MAX_REPORTED_ERRORS);
        problems
    }

    /// The operation's parameters over its path's.
    fn parameters<'a>(&'a self, found: &Operation<'a>) -> Vec<&'a Value> {
        let mut by_name = BTreeMap::new();
        for level in [found.item, found.operation] {
            let list = level.get("parameters").and_then(Value::as_array);
            for parameter in list.into_iter().flatten() {
                let parameter = self.resolve(parameter);
                let text = |key: &str| parameter.get(key).and_then(Value::as_str);
                if let (Some(place), Some(name)) = (text("in"), text("name")) {
                    by_name.insert((place, name), parameter);
                }
            }
        }
        by_name.into_values().collect()
    }

    fn check_parameter(
        &self,
        parameter: &Value,
        call: &Incoming,
        path_values: &BTreeMap<String, String>,
        problems: &mut Vec<String>,
    ) {
        let text = |key: &str| {
            parameter
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        let (place, name) = (text("in"), text("name"));
        let sent: Vec<String> = match place {
            "path" => path_values.get(name).cloned().into_iter().collect(),
            "query" => call
                .query
                .iter()
                .filter(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .collect(),
            "header"
                if !["accept", "authorization", "content-type"]
                    .iter()
                    .any(|own| name.eq_ignore_ascii_case(own)) =>
            {
                call.header(name).map(str::to_owned).into_iter().collect()
            }
            "body" => {
                self.check_request_body(parameter, call, problems);
                return;
            }
            _ => return,
        };
        let is_required = parameter.get("required") == Some(&Value::Bool(true));
        if sent.is_empty() {
            let is_nested = parameter.get("style").and_then(Value::as_str) == Some("deepObject");
            if is_required && !is_nested {
                problems.push(format!("the {place} parameter {name} is missing"));
            }
            return;
        }
        let schema = match self.format {
            SpecFormat::OpenApi3 => parameter.get("schema"),
            SpecFormat::Swagger2 => Some(parameter),
        };
        let Some(schema) = schema else {
            return;
        };
        let Some(value) = self.read_as(schema, &sent) else {
            return;
        };
        let schema = parameter_schema(self.format, schema);
        for error in schema::validate(&self.schema_root(&schema), &value) {
            problems.push(format!(
                "the {place} parameter {name}{}: {}",
                error.path, error.message
            ));
        }
    }

    /// Text as the type its schema has; `None` for objects, whose spelling
    /// in a URL varies.
    fn read_as(&self, schema: &Value, sent: &[String]) -> Option<Value> {
        let schema = self.resolve(schema);
        let kind = match schema.get("type") {
            Some(Value::String(kind)) => kind.as_str(),
            Some(Value::Array(kinds)) => kinds
                .iter()
                .filter_map(Value::as_str)
                .find(|kind| *kind != "null")?,
            _ => return None,
        };
        let first = sent.first()?;
        match kind {
            "object" => None,
            "array" => {
                let parts: Vec<&str> = if sent.len() == 1 {
                    first.split(',').collect()
                } else {
                    sent.iter().map(String::as_str).collect()
                };
                // A list in a list has no spelling in a URL, and one that
                // contains itself has no end.
                let items = schema
                    .get("items")
                    .filter(|items| !is_list(self.resolve(items)));
                let read = |part: &str| {
                    items
                        .and_then(|items| self.read_as(items, &[part.to_owned()]))
                        .unwrap_or_else(|| Value::from(part))
                };
                Some(Value::Array(parts.into_iter().map(read).collect()))
            }
            "integer" | "number" | "boolean" => Some(
                serde_json::from_str::<Value>(first)
                    .ok()
                    .filter(|value| value.is_number() || value.is_boolean())
                    .unwrap_or_else(|| Value::from(first.as_str())),
            ),
            _ => Some(Value::from(first.as_str())),
        }
    }

    /// `body` is an OpenAPI 3 request body or a Swagger 2 body parameter.
    fn check_request_body(&self, body: &Value, call: &Incoming, problems: &mut Vec<String>) {
        if call.body.is_empty() {
            if body.get("required") == Some(&Value::Bool(true)) {
                problems.push("the body is missing".to_owned());
            }
            return;
        }
        let schema = match self.format {
            SpecFormat::Swagger2 => body.get("schema"),
            SpecFormat::OpenApi3 => {
                let Some(content) = body.get("content").and_then(Value::as_object) else {
                    return;
                };
                let Some(media) = media_type(call.header("content-type")) else {
                    problems.push("the request has no Content-Type".to_owned());
                    return;
                };
                let declared = content
                    .iter()
                    .find(|(declared, _)| media_matches(&declared.to_ascii_lowercase(), &media));
                let Some((_, entry)) = declared else {
                    let allowed: Vec<&str> = content.keys().map(String::as_str).collect();
                    problems.push(format!(
                        "Content-Type {media} is not one of {}",
                        allowed.join(", ")
                    ));
                    return;
                };
                entry.get("schema").filter(|_| is_json_media(&media))
            }
        };
        let Some(schema) = schema else {
            return;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&call.body) else {
            problems.push("the body is not JSON".to_owned());
            return;
        };
        for error in schema::validate(&self.schema_root(schema), &value) {
            let at = if error.path.is_empty() {
                "/"
            } else {
                &error.path
            };
            problems.push(format!("the body at {at}: {}", error.message));
        }
    }
}

struct Content<'a> {
    media: String,
    example: Option<&'a Value>,
    schema: Option<&'a Value>,
}

fn path_values(template: &str, path: &str) -> BTreeMap<String, String> {
    let names: Vec<&str> = template.trim_matches('/').split('/').collect();
    let segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    let skipped = segments.len().saturating_sub(names.len());
    names
        .iter()
        .zip(&segments[skipped..])
        .filter_map(|(name, segment)| {
            let name = name.strip_prefix('{')?.strip_suffix('}')?;
            Some((name.to_owned(), decode_path_segment(segment)))
        })
        .collect()
}

fn is_list(schema: &Value) -> bool {
    match schema.get("type") {
        Some(Value::String(kind)) => kind == "array",
        Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind == "array"),
        _ => false,
    }
}

/// A media type that can be sent: a range becomes a type within it.
fn concrete(media: &str) -> String {
    match media.trim() {
        "*/*" | "application/*" => "application/json".to_owned(),
        "text/*" => "text/plain".to_owned(),
        media => media.to_owned(),
    }
}

/// A Swagger 2 parameter is its own schema, with a `required` that is not
/// JSON Schema's.
fn parameter_schema(format: SpecFormat, schema: &Value) -> Value {
    let mut schema = schema.clone();
    if format == SpecFormat::Swagger2
        && let Some(map) = schema.as_object_mut()
    {
        map.remove("required");
    }
    match schema {
        Value::Object(_) => schema,
        _ => json!({}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract() -> Contract {
        Contract::new(
            SpecFormat::OpenApi3,
            json!({
                "openapi": "3.0.3",
                "servers": [{"url": "https://api.test/v1"}],
                "paths": {
                    "/pets/{id}": {
                        "parameters": [{"name": "id", "in": "path", "required": true, "schema": {"type": "integer"}}],
                        "get": {
                            "parameters": [
                                {"name": "tags", "in": "query", "schema": {"type": "array", "items": {"enum": ["a", "b"], "type": "string"}}},
                                {"name": "X-Tenant", "in": "header", "required": true, "schema": {"type": "string"}}
                            ],
                            "responses": {
                                "default": {"description": "error", "content": {"application/json": {"example": {"code": 1}}}},
                                "404": {"description": "none"},
                                "200": {"description": "ok", "content": {
                                    "text/plain": {"example": "a pet"},
                                    "application/json": {"schema": {"type": "object", "properties": {
                                        "id": {"type": "integer", "example": "not a number"},
                                        "name": {"type": "string", "example": "Rex"}
                                    }}}
                                }}
                            }
                        },
                        "put": {
                            "requestBody": {"required": true, "content": {"application/json": {"schema": {
                                "type": "object", "required": ["name"], "properties": {"name": {"type": "string"}}
                            }}}},
                            "responses": {"204": {"description": "saved"}}
                        }
                    }
                }
            }),
        )
    }

    #[test]
    fn an_operation_answers_with_its_example_or_its_schema() {
        let contract = contract();
        let usual = contract.answer("GET", "/v1/pets/7", None).unwrap();
        assert_eq!(usual.status, 200);
        assert_eq!(usual.content_type.as_deref(), Some("application/json"));
        assert_eq!(
            usual.body, r#"{"id":1,"name":"string"}"#,
            "an example that breaks its schema is not used"
        );
        let missing = contract.answer("GET", "/pets/7", Some(404)).unwrap();
        assert_eq!((missing.status, missing.body.as_str()), (404, ""));
        let other = contract.answer("GET", "/pets/7", Some(500)).unwrap();
        assert_eq!((other.status, other.body.as_str()), (500, r#"{"code":1}"#));
        assert_eq!(contract.answer("PUT", "/pets/7", None).unwrap().status, 204);
        assert_eq!(contract.answer("DELETE", "/pets/7", None), None);
        assert_eq!(contract.answer("GET", "/cats", None), None);
        assert!(contract.answer("HEAD", "/pets/7", None).is_some());
    }

    fn problems(method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Vec<String> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let call = Incoming {
            method: method.into(),
            path: path.into(),
            query: crate::url::parse_query(query),
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            body: body.into(),
        };
        contract().request_problems(&call, path)
    }

    #[test]
    fn parameters_are_read_as_their_type() {
        let tenant = [("x-tenant", "acme")];
        assert_eq!(problems("GET", "/v1/pets/7?tags=a,b", &tenant, ""), [""; 0]);
        let found = problems("GET", "/v1/pets/seven?tags=a&tags=c", &[], "");
        assert_eq!(found.len(), 3, "{found:?}");
        let has = |start: &str| found.iter().any(|problem| problem.starts_with(start));
        assert!(has("the path parameter id: "));
        assert!(has("the query parameter tags/1: "));
        assert!(has("the header parameter X-Tenant is missing"));
    }

    #[test]
    fn a_list_parameter_that_contains_itself_is_read_once() {
        let contract = Contract::new(
            SpecFormat::OpenApi3,
            json!({
                "components": {"schemas": {"Loop": {"type": "array", "items": {"$ref": "#/components/schemas/Loop"}}}},
                "paths": {"/a/{id}": {"get": {"parameters": [
                    {"name": "id", "in": "path", "schema": {"$ref": "#/components/schemas/Loop"}}
                ]}}}
            }),
        );
        let call = Incoming {
            method: "GET".into(),
            ..Incoming::default()
        };
        assert!(!contract.request_problems(&call, "/a/1").is_empty());
    }

    #[test]
    fn a_body_is_checked_for_its_type_and_schema() {
        let json = [("content-type", "application/json; charset=utf-8")];
        let one = |headers: &[(&str, &str)], body: &str| {
            let mut found = problems("PUT", "/pets/7", headers, body);
            assert!(found.len() < 2, "{found:?}");
            found.pop().unwrap_or_default()
        };
        assert_eq!(one(&json, r#"{"name":"Rex"}"#), "");
        assert_eq!(one(&json, ""), "the body is missing");
        assert_eq!(one(&json, "{"), "the body is not JSON");
        assert!(one(&json, "{}").contains("name"));
        assert!(one(&[("content-type", "text/plain")], "x").contains("text/plain is not one of"));
        assert_eq!(one(&[], "x"), "the request has no Content-Type");
        assert!(problems("GET", "/cats", &[], "").is_empty());
    }
}
