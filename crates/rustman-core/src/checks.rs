use std::cell::OnceCell;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::environment::AppEnvironment;
use crate::domain::response::HttpResponse;
use crate::json_path::JsonPath;
use crate::script::{ScriptsOutcome, TestResult};

const MAX_ACTUAL_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "arg", rename_all = "snake_case")]
pub enum Subject {
    Status,
    Time,
    Header(String),
    Json(String),
    Body,
    Size,
}

impl Subject {
    pub fn label(&self) -> String {
        match self {
            Self::Status => "status".to_owned(),
            Self::Time => "time (ms)".to_owned(),
            Self::Header(name) => format!("header {name}"),
            Self::Json(path) => format!("JSON {path}"),
            Self::Body => "body".to_owned(),
            Self::Size => "size (bytes)".to_owned(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Status => "Status",
            Self::Time => "Time",
            Self::Header(_) => "Header",
            Self::Json(_) => "JSON path",
            Self::Body => "Body",
            Self::Size => "Size",
        }
    }

    pub fn argument(&self) -> Option<&str> {
        match self {
            Self::Header(arg) | Self::Json(arg) => Some(arg),
            _ => None,
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Self::Status | Self::Time | Self::Size)
    }

    pub fn with_kind(&self, kind: &str) -> Self {
        let argument = self.argument().unwrap_or_default().to_owned();
        match kind {
            "Status" => Self::Status,
            "Time" => Self::Time,
            "Header" => Self::Header(argument),
            "JSON path" => Self::Json(argument),
            "Size" => Self::Size,
            _ => Self::Body,
        }
    }

    pub fn with_argument(&self, argument: String) -> Self {
        match self {
            Self::Header(_) => Self::Header(argument),
            Self::Json(_) => Self::Json(argument),
            other => other.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Equals,
    NotEquals,
    LessThan,
    GreaterThan,
    Contains,
    NotContains,
    Exists,
    NotExists,
    MatchesSchema,
}

impl Op {
    pub const ALL: [Op; 9] = [
        Op::Equals,
        Op::NotEquals,
        Op::LessThan,
        Op::GreaterThan,
        Op::Contains,
        Op::NotContains,
        Op::Exists,
        Op::NotExists,
        Op::MatchesSchema,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Equals => "equals",
            Self::NotEquals => "does not equal",
            Self::LessThan => "is less than",
            Self::GreaterThan => "is greater than",
            Self::Contains => "contains",
            Self::NotContains => "does not contain",
            Self::Exists => "exists",
            Self::NotExists => "does not exist",
            Self::MatchesSchema => "matches JSON schema",
        }
    }

    pub fn takes_value(self) -> bool {
        !matches!(self, Self::Exists | Self::NotExists)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    pub subject: Subject,
    pub op: Op,
    #[serde(default)]
    pub expected: String,
}

fn enabled_by_default() -> bool {
    true
}

impl Check {
    pub fn new(subject: Subject, op: Op, expected: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            enabled: true,
            subject,
            op,
            expected: expected.into(),
        }
    }

    pub fn name(&self) -> String {
        let mut name = format!("{} {}", self.subject.label(), self.op.label());
        if self.op.takes_value() {
            name.push(' ');
            if self.op == Op::MatchesSchema {
                name.push_str(&shorten(&self.expected));
            } else {
                name.push_str(&self.expected);
            }
        }
        name
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VariableScope {
    Environment,
    Collection,
    Global,
}

impl VariableScope {
    pub const ALL: [VariableScope; 3] = [Self::Environment, Self::Collection, Self::Global];

    pub fn label(self) -> &'static str {
        match self {
            Self::Environment => "Environment",
            Self::Collection => "Collection",
            Self::Global => "Global",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extractor {
    pub id: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    pub from: Subject,
    pub scope: VariableScope,
    pub name: String,
}

impl Extractor {
    pub fn new(from: Subject, scope: VariableScope, name: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            enabled: true,
            from,
            scope,
            name: name.into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checks {
    #[serde(default)]
    pub rules: Vec<Check>,
    #[serde(default)]
    pub extractors: Vec<Extractor>,
}

impl Checks {
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.extractors.is_empty()
    }
}

enum Found {
    Value(String),
    Missing,
    BadPath(String),
}

struct Probe<'a> {
    response: &'a HttpResponse,
    json: OnceCell<Option<Value>>,
}

impl<'a> Probe<'a> {
    fn new(response: &'a HttpResponse) -> Self {
        Self {
            response,
            json: OnceCell::new(),
        }
    }

    fn lookup(&self, subject: &Subject) -> Found {
        let response = self.response;
        match subject {
            Subject::Status => Found::Value(response.status.to_string()),
            Subject::Time => Found::Value(response.duration_ms.to_string()),
            Subject::Size => Found::Value(response.body_size.to_string()),
            Subject::Body => Found::Value(response.body.clone()),
            Subject::Header(name) => response
                .headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name.trim()))
                .map_or(Found::Missing, |(_, value)| Found::Value(value.clone())),
            Subject::Json(path) => self.json_value(path),
        }
    }

    fn schema_check(&self, subject: &Subject, schema: &str) -> Result<(), String> {
        let instance = match subject {
            Subject::Body => serde_json::from_str::<Value>(&self.response.body)
                .map_err(|_| "body is not JSON".to_owned())?,
            Subject::Json(path) => {
                let path = JsonPath::parse(path).map_err(|e| format!("bad path: {e}"))?;
                let root = self.json_root().ok_or("body is not JSON")?;
                match path.select(root).items.first() {
                    Some(selected) => selected.value.clone(),
                    None => return Err("missing".to_owned()),
                }
            }
            _ => return Err("a schema applies to the body or a JSON path".to_owned()),
        };
        let schema = serde_json::from_str::<Value>(schema)
            .map_err(|e| format!("the schema is not JSON: {e}"))?;
        let problems = crate::schema::validate(&schema, &instance);
        match problems.first() {
            None => Ok(()),
            Some(first) => Err(format!(
                "{}: {}",
                if first.path.is_empty() {
                    "/"
                } else {
                    &first.path
                },
                first.message
            )),
        }
    }

    fn json_root(&self) -> Option<&Value> {
        self.json
            .get_or_init(|| serde_json::from_str(&self.response.body).ok())
            .as_ref()
    }

    fn json_value(&self, path: &str) -> Found {
        let path = match JsonPath::parse(path) {
            Ok(path) => path,
            Err(error) => return Found::BadPath(error.to_string()),
        };
        let root = self
            .json
            .get_or_init(|| serde_json::from_str(&self.response.body).ok());
        let Some(root) = root else {
            return Found::Missing;
        };
        match path.select(root).items.first() {
            Some(selected) => Found::Value(value_text(selected.value)),
            None => Found::Missing,
        }
    }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    text.parse::<f64>().ok().filter(|n| n.is_finite())
}

fn same(actual: &str, expected: &str) -> bool {
    match (number(actual), number(expected)) {
        (Some(a), Some(b)) => (a - b).abs() < f64::EPSILON,
        _ => actual == expected,
    }
}

fn holds(op: Op, actual: Option<&str>, expected: &str) -> bool {
    match op {
        Op::Exists => actual.is_some(),
        Op::NotExists => actual.is_none(),
        Op::Equals => actual.is_some_and(|a| same(a, expected)),
        Op::NotEquals => actual.is_none_or(|a| !same(a, expected)),
        Op::LessThan | Op::GreaterThan => {
            let (Some(a), Some(b)) = (actual.and_then(number), number(expected)) else {
                return false;
            };
            if op == Op::LessThan { a < b } else { a > b }
        }
        Op::Contains => actual.is_some_and(|a| a.contains(expected)),
        Op::NotContains => actual.is_none_or(|a| !a.contains(expected)),
        Op::MatchesSchema => false,
    }
}

fn shorten(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if flat.chars().count() <= MAX_ACTUAL_CHARS {
        flat
    } else {
        let head: String = flat.chars().take(MAX_ACTUAL_CHARS).collect();
        format!("{head}…")
    }
}

fn responded(response: &HttpResponse) -> bool {
    response.error.is_none() && response.status != 0
}

pub struct VariableSet {
    pub scope: VariableScope,
    pub name: String,
    pub value: String,
}

#[derive(Default)]
pub struct CheckOutcome {
    pub tests: Vec<TestResult>,
    pub sets: Vec<VariableSet>,
}

pub fn evaluate(checks: &Checks, response: &HttpResponse) -> CheckOutcome {
    let mut outcome = CheckOutcome::default();
    let probe = Probe::new(response);
    let responded = responded(response);
    for check in checks.rules.iter().filter(|c| c.enabled) {
        let name = check.name();
        if !responded {
            outcome.tests.push(TestResult {
                name: format!("{name} (no response)"),
                passed: false,
            });
            continue;
        }
        if check.op == Op::MatchesSchema {
            let result = probe.schema_check(&check.subject, &check.expected);
            let passed = result.is_ok();
            outcome.tests.push(TestResult {
                name: match result {
                    Ok(()) => name,
                    Err(note) => format!("{name} ({})", shorten(&note)),
                },
                passed,
            });
            continue;
        }
        let (passed, note) = match probe.lookup(&check.subject) {
            Found::Value(actual) => (
                holds(check.op, Some(&actual), &check.expected),
                format!("got {}", shorten(&actual)),
            ),
            Found::Missing => (holds(check.op, None, &check.expected), "missing".to_owned()),
            Found::BadPath(error) => (false, format!("bad path: {error}")),
        };
        outcome.tests.push(TestResult {
            name: if passed {
                name
            } else {
                format!("{name} ({note})")
            },
            passed,
        });
    }
    for extractor in checks.extractors.iter().filter(|e| e.enabled) {
        let name = extractor.name.trim();
        if name.is_empty() {
            continue;
        }
        let failure = if responded {
            match probe.lookup(&extractor.from) {
                Found::Value(value) => {
                    outcome.sets.push(VariableSet {
                        scope: extractor.scope,
                        name: name.to_owned(),
                        value,
                    });
                    continue;
                }
                Found::Missing => "no match".to_owned(),
                Found::BadPath(error) => format!("bad path: {error}"),
            }
        } else {
            "no response".to_owned()
        };
        outcome.tests.push(TestResult {
            name: format!("save {name} from {}: {failure}", extractor.from.label()),
            passed: false,
        });
    }
    outcome
}

pub fn apply(
    checks: &Checks,
    response: &HttpResponse,
    env: Option<&mut AppEnvironment>,
    outcome: &mut ScriptsOutcome,
) {
    if checks.is_empty() {
        return;
    }
    let checked = evaluate(checks, response);
    outcome.tests.extend(checked.tests);
    let mut env = env;
    for set in checked.sets {
        match set.scope {
            VariableScope::Environment => match env.as_deref_mut() {
                Some(env) => {
                    env.variables.insert(set.name, set.value);
                    outcome.env_changed = true;
                }
                None => outcome.tests.push(TestResult {
                    name: format!("save {}: no environment is selected", set.name),
                    passed: false,
                }),
            },
            VariableScope::Collection => outcome.collection_vars.push((set.name, Some(set.value))),
            VariableScope::Global => outcome.globals.push((set.name, Some(set.value))),
        }
    }
}

pub fn script_export(checks: &Checks) -> String {
    let mut out = String::new();
    for check in checks.rules.iter().filter(|c| c.enabled) {
        match accessor(&check.subject) {
            Some(read) => out.push_str(&check_script(check, &read)),
            None => out.push_str(&format!(
                "// rustman check skipped, not expressible as a script: {}\n",
                single_line(&check.name())
            )),
        }
    }
    for extractor in checks.extractors.iter().filter(|e| e.enabled) {
        let name = extractor.name.trim();
        if name.is_empty() {
            continue;
        }
        match (accessor(&extractor.from), setter(extractor.scope)) {
            (Some(read), setter) => out.push_str(&format!(
                "(function () {{ const v = {read}; if (v !== undefined) {{ {setter}({}, {RM_TEXT}(v)); }} }})();\n",
                js_string(name)
            )),
            (None, _) => out.push_str(&format!(
                "// rustman extractor skipped, not expressible as a script: {}\n",
                single_line(name)
            )),
        }
    }
    if out.is_empty() {
        return out;
    }
    format!("{RM_PRELUDE}{out}")
}

const RM_TEXT: &str = "__rmText";

const RM_PRELUDE: &str = "const __rmText = function (v) { return typeof v === \"string\" ? v : (typeof v === \"object\" && v !== null ? JSON.stringify(v) : String(v)); };\nconst __rmNum = function (t) { t = String(t).trim(); if (t === \"\") return NaN; return Number(t); };\nconst __rmSame = function (a, b) { const x = __rmNum(a), y = __rmNum(b); return (!isNaN(x) && !isNaN(y)) ? x === y : a === b; };\n";

fn single_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn setter(scope: VariableScope) -> &'static str {
    match scope {
        VariableScope::Environment => "pm.environment.set",
        VariableScope::Collection => "pm.collectionVariables.set",
        VariableScope::Global => "pm.globals.set",
    }
}

fn js_string(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

fn accessor(subject: &Subject) -> Option<String> {
    match subject {
        Subject::Status => Some("pm.response.code".to_owned()),
        Subject::Time => Some("pm.response.responseTime".to_owned()),
        Subject::Body => Some("pm.response.text()".to_owned()),
        Subject::Header(name) => Some(format!(
            "(function () {{ const h = pm.response.headers.get({}); return (h === undefined || h === null) ? undefined : h; }})()",
            js_string(name.trim())
        )),
        Subject::Json(path) => {
            let chain = JsonPath::parse(path).ok()?.js_accessor()?;
            Some(format!(
                "(function () {{ try {{ return pm.response.json(){chain}; }} catch (e) {{ return undefined; }} }})()"
            ))
        }
        Subject::Size => None,
    }
}

fn schema_condition(subject: &Subject, expected: &str) -> String {
    let data = match subject {
        Subject::Body => "JSON.parse(v)",
        Subject::Json(_) => "v",
        _ => return "false".to_owned(),
    };
    format!(
        "v !== undefined && (function () {{ try {{ return tv4.validate({data}, JSON.parse({expected})); }} catch (e) {{ return false; }} }})()"
    )
}

fn check_script(check: &Check, read: &str) -> String {
    let name = js_string(&check.name());
    let expected = js_string(&check.expected);
    let condition = match check.op {
        Op::Exists => "v !== undefined".to_owned(),
        Op::NotExists => "v === undefined".to_owned(),
        Op::Equals => format!("v !== undefined && __rmSame({RM_TEXT}(v), {expected})"),
        Op::NotEquals => format!("v === undefined || !__rmSame({RM_TEXT}(v), {expected})"),
        Op::LessThan => format!(
            "v !== undefined && !isNaN(__rmNum({RM_TEXT}(v))) && !isNaN(__rmNum({expected})) && __rmNum({RM_TEXT}(v)) < __rmNum({expected})"
        ),
        Op::GreaterThan => format!(
            "v !== undefined && !isNaN(__rmNum({RM_TEXT}(v))) && !isNaN(__rmNum({expected})) && __rmNum({RM_TEXT}(v)) > __rmNum({expected})"
        ),
        Op::Contains => format!("v !== undefined && {RM_TEXT}(v).indexOf({expected}) !== -1"),
        Op::NotContains => format!("v === undefined || {RM_TEXT}(v).indexOf({expected}) === -1"),
        Op::MatchesSchema => schema_condition(&check.subject, &expected),
    };
    format!(
        "pm.test({name}, function () {{ const v = {read}; if (!({condition})) {{ throw new Error(\"check failed\"); }} }});\n"
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn response(status: u16, body: &str) -> HttpResponse {
        HttpResponse {
            status,
            body: body.to_owned(),
            body_size: body.len(),
            duration_ms: 120,
            headers: HashMap::from([("Content-Type".to_owned(), "application/json".to_owned())]),
            ..HttpResponse::default()
        }
    }

    fn run(rules: Vec<Check>, response: &HttpResponse) -> Vec<TestResult> {
        evaluate(
            &Checks {
                rules,
                extractors: Vec::new(),
            },
            response,
        )
        .tests
    }

    fn one(subject: Subject, op: Op, expected: &str, response: &HttpResponse) -> TestResult {
        run(vec![Check::new(subject, op, expected)], response).remove(0)
    }

    #[test]
    fn a_schema_check_validates_the_body_or_a_selected_value() {
        let r = response(200, r#"{"id": 7, "tags": ["a"], "o": {"k": 1}}"#);
        let schema =
            r#"{"type":"object","required":["id"],"properties":{"id":{"type":"integer"}}}"#;
        assert!(one(Subject::Body, Op::MatchesSchema, schema, &r).passed);
        assert!(
            one(
                Subject::Json("$.o".into()),
                Op::MatchesSchema,
                r#"{"required":["k"]}"#,
                &r
            )
            .passed
        );
        assert!(
            one(
                Subject::Json("$.tags[0]".into()),
                Op::MatchesSchema,
                r#"{"type":"string"}"#,
                &r
            )
            .passed
        );

        let failed = one(
            Subject::Body,
            Op::MatchesSchema,
            r#"{"required":["name"]}"#,
            &r,
        );
        assert!(!failed.passed);
        assert!(failed.name.contains("(/: "), "{}", failed.name);

        let wrong = one(
            Subject::Json("$.id".into()),
            Op::MatchesSchema,
            r#"{"type":"string"}"#,
            &r,
        );
        assert!(
            !wrong.passed && wrong.name.contains("(/: "),
            "{}",
            wrong.name
        );
        assert!(!one(Subject::Json("$.nope".into()), Op::MatchesSchema, "{}", &r).passed);
        assert!(!one(Subject::Status, Op::MatchesSchema, "{}", &r).passed);
        assert!(!one(Subject::Body, Op::MatchesSchema, "{", &r).passed);
        assert!(
            !one(
                Subject::Body,
                Op::MatchesSchema,
                "{}",
                &response(200, "nope")
            )
            .passed
        );
    }

    #[test]
    fn status_and_time_compare_numerically() {
        let r = response(200, "{}");
        assert!(one(Subject::Status, Op::Equals, "200", &r).passed);
        assert!(one(Subject::Status, Op::Equals, "200.0", &r).passed);
        assert!(!one(Subject::Status, Op::Equals, "404", &r).passed);
        assert!(one(Subject::Status, Op::NotEquals, "404", &r).passed);
        assert!(one(Subject::Time, Op::LessThan, "500", &r).passed);
        assert!(!one(Subject::Time, Op::GreaterThan, "500", &r).passed);
        assert!(one(Subject::Size, Op::GreaterThan, "1", &r).passed);
        assert!(!one(Subject::Status, Op::LessThan, "abc", &r).passed);
    }

    #[test]
    fn a_failed_check_names_the_actual_value() {
        let r = response(404, "{}");
        let result = one(Subject::Status, Op::Equals, "200", &r);
        assert_eq!(result.name, "status equals 200 (got 404)");
        assert!(!result.passed);
        let passed = one(Subject::Status, Op::Equals, "404", &r);
        assert_eq!(passed.name, "status equals 404");
    }

    #[test]
    fn headers_are_found_without_regard_to_case() {
        let r = response(200, "{}");
        assert!(
            one(
                Subject::Header("content-type".into()),
                Op::Contains,
                "json",
                &r
            )
            .passed
        );
        assert!(one(Subject::Header(" CONTENT-TYPE ".into()), Op::Exists, "", &r).passed);
        assert!(one(Subject::Header("x-none".into()), Op::NotExists, "", &r).passed);
        let missing = one(Subject::Header("x-none".into()), Op::Equals, "a", &r);
        assert_eq!(missing.name, "header x-none equals a (missing)");
        assert!(one(Subject::Header("x-none".into()), Op::NotContains, "a", &r).passed);
    }

    #[test]
    fn json_paths_check_values_and_existence() {
        let r = response(
            200,
            "{\"id\":7,\"name\":\"ann\",\"tags\":[\"a\",\"b\"],\"n\":null,\"o\":{\"k\":1}}",
        );
        assert!(one(Subject::Json("$.id".into()), Op::Exists, "", &r).passed);
        assert!(one(Subject::Json("$.id".into()), Op::Equals, "7", &r).passed);
        assert!(one(Subject::Json("$.name".into()), Op::Equals, "ann", &r).passed);
        assert!(one(Subject::Json("$.tags[1]".into()), Op::Equals, "b", &r).passed);
        assert!(one(Subject::Json("$.n".into()), Op::Exists, "", &r).passed);
        assert!(one(Subject::Json("$.n".into()), Op::Equals, "null", &r).passed);
        assert!(one(Subject::Json("$.nope".into()), Op::NotExists, "", &r).passed);
        assert!(one(Subject::Json("$.o".into()), Op::Contains, "\"k\"", &r).passed);
        assert!(one(Subject::Json("$.id".into()), Op::GreaterThan, "5", &r).passed);
        assert!(
            one(
                Subject::Json("$.tags[?(@ == 'b')]".into()),
                Op::Exists,
                "",
                &r
            )
            .passed
        );
    }

    #[test]
    fn a_bad_path_or_a_non_json_body_fails_clearly() {
        let r = response(200, "{\"a\":1}");
        let bad = one(Subject::Json("$.a[".into()), Op::Exists, "", &r);
        assert!(!bad.passed);
        assert!(bad.name.contains("bad path"));
        let html = response(200, "<html>");
        assert!(!one(Subject::Json("$.a".into()), Op::Exists, "", &html).passed);
        assert!(one(Subject::Json("$.a".into()), Op::NotExists, "", &html).passed);
    }

    #[test]
    fn body_contains_and_disabled_checks() {
        let r = response(200, "hello world");
        assert!(one(Subject::Body, Op::Contains, "world", &r).passed);
        assert!(one(Subject::Body, Op::NotContains, "panicked at", &r).passed);
        let mut off = Check::new(Subject::Status, Op::Equals, "500");
        off.enabled = false;
        assert!(run(vec![off], &r).is_empty());
    }

    #[test]
    fn long_actual_values_are_shortened() {
        let r = response(200, &"x".repeat(500));
        let result = one(Subject::Body, Op::Equals, "y", &r);
        assert!(result.name.chars().count() < 160);
        assert!(result.name.contains('…'));
    }

    #[test]
    fn a_failed_response_fails_every_check() {
        let failed = HttpResponse {
            error: Some("connection refused".to_owned()),
            ..HttpResponse::default()
        };
        let result = one(Subject::Status, Op::Equals, "200", &failed);
        assert!(!result.passed);
        assert!(result.name.ends_with("(no response)"));
        let none = one(Subject::Header("a".into()), Op::NotExists, "", &failed);
        assert!(!none.passed);
    }

    #[test]
    fn extractors_set_variables_in_their_scope() {
        let r = response(200, "{\"token\":\"abc\",\"count\":3}");
        let checks = Checks {
            rules: Vec::new(),
            extractors: vec![
                Extractor::new(
                    Subject::Json("$.token".into()),
                    VariableScope::Environment,
                    "token",
                ),
                Extractor::new(
                    Subject::Json("$.count".into()),
                    VariableScope::Collection,
                    "count",
                ),
                Extractor::new(Subject::Status, VariableScope::Global, "code"),
                Extractor::new(
                    Subject::Json("$.missing".into()),
                    VariableScope::Environment,
                    "gone",
                ),
                Extractor::new(Subject::Body, VariableScope::Environment, "  "),
            ],
        };
        let mut env = AppEnvironment {
            id: "e".into(),
            name: "e".into(),
            variables: Default::default(),
            is_active: true,
            ..Default::default()
        };
        let mut outcome = ScriptsOutcome::default();
        apply(&checks, &r, Some(&mut env), &mut outcome);
        assert_eq!(env.variables.get("token").map(String::as_str), Some("abc"));
        assert!(outcome.env_changed);
        assert_eq!(
            outcome.collection_vars,
            vec![("count".to_owned(), Some("3".to_owned()))]
        );
        assert_eq!(
            outcome.globals,
            vec![("code".to_owned(), Some("200".to_owned()))]
        );
        assert_eq!(outcome.tests.len(), 1);
        assert!(!outcome.tests[0].passed);
        assert!(outcome.tests[0].name.contains("gone"));
        assert!(outcome.tests[0].name.contains("no match"));
    }

    #[test]
    fn an_environment_extractor_without_an_environment_says_so() {
        let r = response(200, "{\"a\":1}");
        let checks = Checks {
            rules: Vec::new(),
            extractors: vec![Extractor::new(
                Subject::Json("$.a".into()),
                VariableScope::Environment,
                "a",
            )],
        };
        let mut outcome = ScriptsOutcome::default();
        apply(&checks, &r, None, &mut outcome);
        assert!(!outcome.env_changed);
        assert!(outcome.tests[0].name.contains("no environment"));
    }

    #[test]
    fn empty_checks_change_nothing() {
        let mut outcome = ScriptsOutcome::default();
        apply(&Checks::default(), &response(200, "{}"), None, &mut outcome);
        assert_eq!(outcome, ScriptsOutcome::default());
    }

    #[test]
    fn serde_round_trips_and_skips_nothing_needed() {
        let checks = Checks {
            rules: vec![
                Check::new(Subject::Status, Op::Equals, "200"),
                Check::new(Subject::Json("$.a".into()), Op::Exists, ""),
            ],
            extractors: vec![Extractor::new(
                Subject::Header("x".into()),
                VariableScope::Global,
                "h",
            )],
        };
        let text = serde_json::to_string(&checks).unwrap();
        assert!(text.contains("\"kind\":\"status\""));
        assert!(text.contains("\"arg\":\"$.a\""));
        let back: Checks = serde_json::from_str(&text).unwrap();
        assert_eq!(back, checks);
        let minimal: Checks = serde_json::from_str("{}").unwrap();
        assert!(minimal.is_empty());
        let old: Check = serde_json::from_str(
            "{\"id\":\"1\",\"subject\":{\"kind\":\"body\"},\"op\":\"exists\"}",
        )
        .unwrap();
        assert!(old.enabled);
    }

    #[test]
    fn subject_editing_helpers_keep_the_argument() {
        let subject = Subject::Json("$.a".into());
        assert_eq!(subject.with_kind("Header"), Subject::Header("$.a".into()));
        assert_eq!(subject.with_kind("Status"), Subject::Status);
        assert_eq!(
            subject.with_argument("$.b".into()),
            Subject::Json("$.b".into())
        );
        assert_eq!(Subject::Status.with_argument("x".into()), Subject::Status);
        assert!(Subject::Time.is_numeric());
        assert!(!Subject::Body.is_numeric());
        assert_eq!(Subject::Header("h".into()).argument(), Some("h"));
    }

    #[test]
    fn script_export_covers_what_a_script_can_express() {
        let checks = Checks {
            rules: vec![
                Check::new(Subject::Status, Op::Equals, "200"),
                Check::new(Subject::Json("$.a.b[0]".into()), Op::Exists, ""),
                Check::new(Subject::Size, Op::LessThan, "9"),
                Check::new(Subject::Json("$..x".into()), Op::Exists, ""),
            ],
            extractors: vec![Extractor::new(
                Subject::Json("$.t".into()),
                VariableScope::Environment,
                "t",
            )],
        };
        let js = script_export(&checks);
        assert!(js.contains("pm.test(\"status equals 200\""));
        assert!(js.contains("pm.response.json()[\"a\"][\"b\"][0]"));
        assert!(js.contains("// rustman check skipped"));
        assert!(js.contains("pm.environment.set(\"t\""));
        assert_eq!(js.matches("// rustman check skipped").count(), 2);
        assert!(script_export(&Checks::default()).is_empty());
    }
}
