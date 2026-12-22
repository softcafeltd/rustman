mod generate;
mod serve;

use std::sync::Arc;

use serde_json::{Map, Value};

use crate::domain::api_spec::SpecFormat;
use crate::domain::response::HttpResponse;
use crate::schema;
use crate::script::{ScriptsOutcome, TestResult};

pub use serve::SpecAnswer;

const MAX_REPORTED_ERRORS: usize = 10;
const HTTP_METHODS: [&str; 8] = [
    "get", "put", "post", "delete", "options", "head", "patch", "trace",
];

/// An API spec read and ready to check responses against.
#[derive(Debug, Clone, PartialEq)]
pub struct Contract {
    format: SpecFormat,
    doc: Value,
    prefixes: Vec<String>,
}

/// The contract of the collection a request belongs to, if it has a spec.
/// All handles compare equal: a contract is not part of what a script reads.
#[derive(Debug, Clone, Default)]
pub struct ContractHandle(Option<Arc<Contract>>);

impl ContractHandle {
    pub fn new(contract: Contract) -> Self {
        Self(Some(Arc::new(contract)))
    }

    pub fn get(&self) -> Option<&Contract> {
        self.0.as_deref()
    }
}

impl PartialEq for ContractHandle {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for ContractHandle {}

/// Adds the contract's results for a request that got `response` to
/// `outcome`. A request that got no response has nothing to check.
pub fn apply(
    contract: &ContractHandle,
    method: &str,
    url: &str,
    response: &HttpResponse,
    outcome: &mut ScriptsOutcome,
) {
    let Some(contract) = contract.get() else {
        return;
    };
    if response.error.is_some() || response.status == 0 {
        return;
    }
    let content_type = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.as_str());
    outcome.tests.extend(contract.check(Observed {
        method,
        url,
        status: response.status,
        content_type,
        body: &response.body,
    }));
}

/// What came back for a request, as far as the contract cares.
#[derive(Debug, Clone, Copy)]
pub struct Observed<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub status: u16,
    pub content_type: Option<&'a str>,
    pub body: &'a str,
}

impl Contract {
    pub fn new(format: SpecFormat, mut doc: Value) -> Self {
        let prefixes = path_prefixes(format, &doc);
        convert_openapi_schemas(&mut doc);
        Self {
            format,
            doc,
            prefixes,
        }
    }

    pub fn check(&self, observed: Observed<'_>) -> Vec<TestResult> {
        let method = observed.method.to_ascii_lowercase();
        let path = url_path(observed.url);
        let label = format!("{} {}", observed.method.to_ascii_uppercase(), path);
        let Some((template, item)) = self.find_operation(&path) else {
            return vec![fail(&format!("{label} is not in the API spec"))];
        };
        let label = format!("{} {template}", observed.method.to_ascii_uppercase());
        let Some(operation) = item.get(&method).filter(|op| op.is_object()) else {
            return vec![fail(&format!("{label} has no such method in the API spec"))];
        };
        let Some((code, response)) = self.find_response(operation, observed.status) else {
            return vec![fail(&format!(
                "{label} does not declare status {}",
                observed.status
            ))];
        };
        let mut results = self.check_body(&label, operation, response, observed);
        if results.is_empty() {
            results.push(TestResult {
                name: format!("contract: {label} {code} matches the spec"),
                passed: true,
            });
        }
        results
    }

    fn find_operation(&self, request_path: &str) -> Option<(&str, &Value)> {
        let paths = self.doc.get("paths")?.as_object()?;
        let mut best: Option<(usize, &str, &Value)> = None;
        for prefix in self.prefixes.iter().map(String::as_str).chain(Some("")) {
            let Some(rest) = request_path.strip_prefix(prefix) else {
                continue;
            };
            let rest = if rest.is_empty() { "/" } else { rest };
            for (template, item) in paths {
                if let Some(literals) = template_match(template, rest)
                    && best.is_none_or(|(score, ..)| literals > score)
                {
                    best = Some((literals, template, item));
                }
            }
            if best.is_some() {
                break;
            }
        }
        best.map(|(_, template, item)| (template, item))
    }

    fn find_response<'a>(
        &'a self,
        operation: &'a Value,
        status: u16,
    ) -> Option<(String, &'a Value)> {
        let responses = operation.get("responses")?.as_object()?;
        let exact = status.to_string();
        let range = format!("{}XX", status / 100);
        [exact.as_str(), range.as_str(), "default"]
            .into_iter()
            .find_map(|key| {
                responses
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .map(|(k, v)| (k.clone(), self.resolve(v)))
            })
    }

    fn resolve<'a>(&'a self, value: &'a Value) -> &'a Value {
        let mut current = value;
        for _ in 0..8 {
            let Some(pointer) = current
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|r| r.strip_prefix('#'))
            else {
                return current;
            };
            match self.doc.pointer(pointer) {
                Some(next) => current = next,
                None => return current,
            }
        }
        current
    }

    fn check_body(
        &self,
        label: &str,
        operation: &Value,
        response: &Value,
        observed: Observed<'_>,
    ) -> Vec<TestResult> {
        let media = media_type(observed.content_type);
        let declared = self.declared_content(operation, response);
        let Some(declared) = declared else {
            return Vec::new();
        };
        if observed.body.is_empty() && declared.iter().all(|(_, schema)| schema.is_none()) {
            return Vec::new();
        }
        if !declared.is_empty() {
            let Some(media) = media.as_deref() else {
                return vec![fail(&format!("{label}: the response has no Content-Type"))];
            };
            let Some((_, schema)) = declared.iter().find(|(m, _)| media_matches(m, media)) else {
                let allowed: Vec<&str> = declared.iter().map(|(m, _)| m.as_str()).collect();
                return vec![fail(&format!(
                    "{label}: Content-Type {media} is not one of {}",
                    allowed.join(", ")
                ))];
            };
            if let Some(schema) = schema
                && is_json_media(media)
            {
                return self.validate_body(label, schema, observed.body);
            }
        }
        Vec::new()
    }

    fn declared_content<'a>(
        &'a self,
        operation: &'a Value,
        response: &'a Value,
    ) -> Option<Vec<(String, Option<&'a Value>)>> {
        match self.format {
            SpecFormat::OpenApi3 => {
                let content = response.get("content")?.as_object()?;
                Some(
                    content
                        .iter()
                        .map(|(media, entry)| (media.to_ascii_lowercase(), entry.get("schema")))
                        .collect(),
                )
            }
            SpecFormat::Swagger2 => {
                let schema = response.get("schema")?;
                let produces = operation
                    .get("produces")
                    .or_else(|| self.doc.get("produces"))
                    .and_then(Value::as_array);
                let medias: Vec<String> = produces.map_or_else(
                    || vec!["application/json".to_owned()],
                    |list| {
                        list.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_ascii_lowercase)
                            .collect()
                    },
                );
                Some(medias.into_iter().map(|m| (m, Some(schema))).collect())
            }
        }
    }

    fn validate_body(&self, label: &str, schema: &Value, body: &str) -> Vec<TestResult> {
        let Ok(instance) = serde_json::from_str::<Value>(body) else {
            return vec![fail(&format!("{label}: the body is not JSON"))];
        };
        let root = self.schema_root(schema);
        schema::validate(&root, &instance)
            .into_iter()
            .take(MAX_REPORTED_ERRORS)
            .map(|error| {
                let at = if error.path.is_empty() {
                    "/"
                } else {
                    &error.path
                };
                fail(&format!("{label}: {at}: {}", error.message))
            })
            .collect()
    }

    fn schema_root(&self, schema: &Value) -> Value {
        let mut root = match schema {
            Value::Object(map) => map.clone(),
            other => {
                let mut map = Map::new();
                map.insert("allOf".to_owned(), Value::Array(vec![other.clone()]));
                map
            }
        };
        let (key, from) = match self.format {
            SpecFormat::OpenApi3 => ("components", self.doc.get("components")),
            SpecFormat::Swagger2 => ("definitions", self.doc.get("definitions")),
        };
        if let Some(from) = from {
            root.entry(key.to_owned()).or_insert_with(|| from.clone());
        }
        Value::Object(root)
    }
}

fn fail(reason: &str) -> TestResult {
    TestResult {
        name: format!("contract: {reason}"),
        passed: false,
    }
}

fn path_prefixes(format: SpecFormat, doc: &Value) -> Vec<String> {
    let mut prefixes: Vec<String> = match format {
        SpecFormat::OpenApi3 => doc
            .get("servers")
            .and_then(Value::as_array)
            .map(|servers| {
                servers
                    .iter()
                    .filter_map(|s| s.get("url")?.as_str())
                    .map(url_path)
                    .collect()
            })
            .unwrap_or_default(),
        SpecFormat::Swagger2 => doc
            .get("basePath")
            .and_then(Value::as_str)
            .map(|p| vec![p.to_owned()])
            .unwrap_or_default(),
    };
    for prefix in &mut prefixes {
        *prefix = prefix.trim_end_matches('/').to_owned();
    }
    prefixes.retain(|p| !p.is_empty());
    prefixes.sort_by_key(|p| std::cmp::Reverse(p.len()));
    prefixes.dedup();
    prefixes
}

fn url_path(url: &str) -> String {
    let without_query = url.split(['?', '#']).next().unwrap_or_default();
    let after_scheme = without_query
        .split_once("://")
        .map_or(without_query, |(_, rest)| rest);
    let path = match after_scheme.find('/') {
        Some(start) if !without_query.starts_with('/') => &after_scheme[start..],
        Some(_) => after_scheme,
        None if without_query.starts_with('/') => after_scheme,
        None => "/",
    };
    if path.is_empty() {
        "/".to_owned()
    } else {
        path.to_owned()
    }
}

fn template_match(template: &str, path: &str) -> Option<usize> {
    let template_segments: Vec<&str> = template.trim_matches('/').split('/').collect();
    let path_segments: Vec<&str> = path.trim_matches('/').split('/').collect();
    if template_segments.len() != path_segments.len() {
        return None;
    }
    let mut literals = 0;
    for (want, got) in template_segments.iter().zip(&path_segments) {
        if want.starts_with('{') && want.ends_with('}') {
            if got.is_empty() && !template.trim_matches('/').is_empty() {
                return None;
            }
        } else if want == got {
            literals += 1;
        } else {
            return None;
        }
    }
    Some(literals)
}

fn media_type(content_type: Option<&str>) -> Option<String> {
    let media = content_type?.split(';').next()?.trim().to_ascii_lowercase();
    (!media.is_empty()).then_some(media)
}

fn media_matches(declared: &str, actual: &str) -> bool {
    let declared = declared.split(';').next().unwrap_or_default().trim();
    if declared == actual || declared == "*/*" {
        return true;
    }
    declared
        .strip_suffix("/*")
        .is_some_and(|kind| actual.split('/').next() == Some(kind))
}

fn is_json_media(media: &str) -> bool {
    media == "application/json" || media.ends_with("+json")
}

/// OpenAPI 3.0's schema dialect differs from JSON Schema 2020-12 in two
/// ways that matter: `nullable: true`, and boolean `exclusiveMinimum` /
/// `exclusiveMaximum`. Everything else it adds (`example`, `discriminator`,
/// `xml`, ...) is an unknown keyword, which validation ignores.
fn convert_openapi_schemas(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if matches!(map.get("nullable"), Some(Value::Bool(_))) {
                let nullable = map.remove("nullable") == Some(Value::Bool(true));
                if nullable {
                    allow_null(map);
                }
            }
            for (flag, bound) in [
                ("exclusiveMinimum", "minimum"),
                ("exclusiveMaximum", "maximum"),
            ] {
                if let Some(Value::Bool(exclusive)) = map.get(flag).cloned() {
                    map.remove(flag);
                    if exclusive && let Some(limit) = map.remove(bound) {
                        map.insert(flag.to_owned(), limit);
                    }
                }
            }
            map.values_mut().for_each(convert_openapi_schemas);
        }
        Value::Array(items) => items.iter_mut().for_each(convert_openapi_schemas),
        _ => {}
    }
}

fn allow_null(map: &mut Map<String, Value>) {
    match map.get_mut("type") {
        Some(Value::String(kind)) => {
            let kind = std::mem::take(kind);
            map.insert("type".to_owned(), serde_json::json!([kind, "null"]));
        }
        Some(Value::Array(kinds)) => {
            if !kinds.iter().any(|k| k == "null") {
                kinds.push(Value::String("null".to_owned()));
            }
        }
        _ => {
            if let Some(reference) = map.remove("$ref") {
                map.insert(
                    "anyOf".to_owned(),
                    serde_json::json!([{ "$ref": reference }, { "type": "null" }]),
                );
            } else if let Some(Value::Array(options)) = map.get_mut("enum") {
                options.push(Value::Null);
            }
        }
    }
}

pub fn operations(doc: &Value) -> Vec<(String, String)> {
    let Some(paths) = doc.get("paths").and_then(Value::as_object) else {
        return Vec::new();
    };
    paths
        .iter()
        .flat_map(|(path, item)| {
            HTTP_METHODS
                .iter()
                .filter(move |m| item.get(**m).is_some())
                .map(move |m| (m.to_ascii_uppercase(), path.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn petstore() -> Contract {
        Contract::new(
            SpecFormat::OpenApi3,
            json!({
                "openapi": "3.0.3",
                "servers": [{"url": "https://api.test/v1"}],
                "paths": {
                    "/pets": {"get": {"responses": {"200": {"description": "ok", "content": {"application/json": {"schema": {"type": "array", "items": {"$ref": "#/components/schemas/Pet"}}}}}}}},
                    "/pets/{id}": {
                        "get": {"responses": {
                            "200": {"description": "ok", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Pet"}}}},
                            "4XX": {"description": "bad"},
                            "default": {"description": "other"}
                        }}
                    },
                    "/pets/mine": {"get": {"responses": {"204": {"description": "none"}}}}
                },
                "components": {"schemas": {"Pet": {
                    "type": "object",
                    "required": ["id", "name"],
                    "properties": {
                        "id": {"type": "integer", "minimum": 0, "exclusiveMinimum": true},
                        "name": {"type": "string"},
                        "tag": {"type": "string", "nullable": true}
                    }
                }}}
            }),
        )
    }

    fn observed<'a>(method: &'a str, url: &'a str, status: u16, body: &'a str) -> Observed<'a> {
        Observed {
            method,
            url,
            status,
            content_type: Some("application/json; charset=utf-8"),
            body,
        }
    }

    fn names(results: &[TestResult]) -> Vec<(&str, bool)> {
        results
            .iter()
            .map(|r| (r.name.as_str(), r.passed))
            .collect()
    }

    #[test]
    fn a_conforming_response_passes_with_one_test() {
        let results = petstore().check(observed(
            "GET",
            "https://api.test/v1/pets/7",
            200,
            r#"{"id": 7, "name": "Rex", "tag": null}"#,
        ));
        assert_eq!(
            names(&results),
            [("contract: GET /pets/{id} 200 matches the spec", true)]
        );
    }

    #[test]
    fn a_missing_required_field_fails_with_the_pointer() {
        let results = petstore().check(observed(
            "GET",
            "https://api.test/v1/pets/7",
            200,
            r#"{"id": 7}"#,
        ));
        assert_eq!(results.len(), 1);
        assert!(!results[0].passed);
        assert!(
            results[0].name.starts_with("contract: GET /pets/{id}: /: "),
            "{}",
            results[0].name
        );
        assert!(results[0].name.contains("name"));
    }

    #[test]
    fn a_wrong_type_deep_in_an_array_names_its_pointer() {
        let results = petstore().check(observed(
            "GET",
            "https://api.test/v1/pets",
            200,
            r#"[{"id": 1, "name": "a"}, {"id": "x", "name": "b"}]"#,
        ));
        assert!(
            results.iter().any(|r| r.name.contains(": /1/id: ")),
            "{results:?}"
        );
    }

    #[test]
    fn exclusive_minimum_in_the_3_0_form_is_honoured() {
        let results = petstore().check(observed(
            "GET",
            "https://api.test/v1/pets/0",
            200,
            r#"{"id": 0, "name": "a"}"#,
        ));
        assert!(
            results.iter().any(|r| !r.passed && r.name.contains("/id")),
            "{results:?}"
        );
    }

    #[test]
    fn nullable_allows_null() {
        let results = petstore().check(observed(
            "GET",
            "https://api.test/v1/pets/1",
            200,
            r#"{"id": 1, "name": "a", "tag": null}"#,
        ));
        assert!(results.iter().all(|r| r.passed), "{results:?}");
    }

    #[test]
    fn status_ranges_and_default_count_as_declared() {
        let contract = petstore();
        assert!(
            contract
                .check(observed("GET", "https://api.test/v1/pets/1", 404, ""))
                .iter()
                .all(|r| r.passed)
        );
        assert!(
            contract
                .check(observed("GET", "https://api.test/v1/pets/1", 500, ""))
                .iter()
                .all(|r| r.passed)
        );
        let results = contract.check(observed("GET", "https://api.test/v1/pets", 500, ""));
        assert_eq!(
            names(&results),
            [("contract: GET /pets does not declare status 500", false)]
        );
    }

    #[test]
    fn literal_paths_beat_templates() {
        let results = petstore().check(observed("GET", "https://api.test/v1/pets/mine", 204, ""));
        assert_eq!(
            names(&results),
            [("contract: GET /pets/mine 204 matches the spec", true)]
        );
    }

    #[test]
    fn unknown_paths_and_methods_fail() {
        let contract = petstore();
        let results = contract.check(observed("GET", "https://api.test/v1/owners", 200, "{}"));
        assert_eq!(
            names(&results),
            [("contract: GET /v1/owners is not in the API spec", false)]
        );
        let results = contract.check(observed("DELETE", "https://api.test/v1/pets", 200, "{}"));
        assert_eq!(
            names(&results),
            [(
                "contract: DELETE /pets has no such method in the API spec",
                false
            )]
        );
    }

    #[test]
    fn a_content_type_the_spec_does_not_list_fails() {
        let mut seen = observed("GET", "https://api.test/v1/pets", 200, "<x/>");
        seen.content_type = Some("text/xml");
        let results = petstore().check(seen);
        assert!(
            !results[0].passed && results[0].name.contains("text/xml is not one of"),
            "{results:?}"
        );
    }

    #[test]
    fn a_non_json_body_for_a_json_schema_fails() {
        let results = petstore().check(observed("GET", "https://api.test/v1/pets", 200, "nope"));
        assert!(
            results[0].name.ends_with("the body is not JSON"),
            "{results:?}"
        );
    }

    #[test]
    fn swagger_2_uses_base_path_definitions_and_produces() {
        let contract = Contract::new(
            SpecFormat::Swagger2,
            json!({
                "swagger": "2.0",
                "basePath": "/v2",
                "produces": ["application/json"],
                "paths": {"/pets/{id}": {"get": {"responses": {"200": {"description": "ok", "schema": {"$ref": "#/definitions/Pet"}}}}}},
                "definitions": {"Pet": {"type": "object", "required": ["id"], "properties": {"id": {"type": "integer"}}}}
            }),
        );
        let ok = contract.check(observed(
            "GET",
            "http://x.test/v2/pets/3",
            200,
            r#"{"id": 3}"#,
        ));
        assert_eq!(
            names(&ok),
            [("contract: GET /pets/{id} 200 matches the spec", true)]
        );
        let bad = contract.check(observed(
            "GET",
            "http://x.test/v2/pets/3",
            200,
            r#"{"id": "3"}"#,
        ));
        assert!(
            bad.iter().any(|r| !r.passed && r.name.contains("/id")),
            "{bad:?}"
        );
    }

    #[test]
    fn url_paths_drop_scheme_host_query_and_fragment() {
        assert_eq!(url_path("https://a.test/x/y?q=1#f"), "/x/y");
        assert_eq!(url_path("https://a.test"), "/");
        assert_eq!(url_path("/rel/path?x"), "/rel/path");
        assert_eq!(url_path("a.test/x"), "/x");
    }

    #[test]
    fn operations_lists_every_method_and_path() {
        let doc = json!({"paths": {"/a": {"get": {}, "post": {}, "parameters": []}}});
        assert_eq!(
            operations(&doc),
            [
                ("GET".to_owned(), "/a".to_owned()),
                ("POST".to_owned(), "/a".to_owned())
            ]
        );
    }
}
