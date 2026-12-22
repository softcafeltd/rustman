use std::collections::HashMap;

use rustman_core::checks::{
    Check, Checks, Extractor, Op, Subject, VariableScope, evaluate, script_export,
};
use rustman_core::domain::response::HttpResponse;
use rustman_core::script::{Effect, ScriptHost, ScriptInput, ScriptResponse};
use rustman_js::JsHost;

const BODY: &str = "{\"id\": 7, \"name\": \"Lamp\", \"tags\": [\"a\", \"b\"], \"price\": 12.5, \"o\": {\"k\": 1}, \"n\": null}";

fn response() -> HttpResponse {
    HttpResponse {
        status: 201,
        status_text: "Created".to_owned(),
        body: BODY.to_owned(),
        body_size: BODY.len(),
        duration_ms: 42,
        headers: HashMap::from([
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("X-Id".to_owned(), "7".to_owned()),
        ]),
        ..HttpResponse::default()
    }
}

fn script_input() -> ScriptInput {
    ScriptInput {
        method: "POST".into(),
        url: "https://api.test/items".into(),
        response: Some(ScriptResponse {
            status: 201,
            reason: "Created".into(),
            time_ms: 42,
            timings: None,
            messages: Vec::new(),
            body: BODY.into(),
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("X-Id".into(), "7".into()),
            ],
        }),
        ..ScriptInput::default()
    }
}

fn rules() -> Vec<Check> {
    let json = |path: &str| Subject::Json(path.to_owned());
    vec![
        Check::new(Subject::Status, Op::Equals, "201"),
        Check::new(Subject::Status, Op::NotEquals, "200"),
        Check::new(Subject::Status, Op::Equals, "500"),
        Check::new(Subject::Time, Op::LessThan, "100"),
        Check::new(Subject::Time, Op::GreaterThan, "100"),
        Check::new(Subject::Header("content-type".into()), Op::Contains, "json"),
        Check::new(Subject::Header("X-Id".into()), Op::Equals, "7"),
        Check::new(Subject::Header("x-missing".into()), Op::NotExists, ""),
        Check::new(Subject::Header("x-missing".into()), Op::Exists, ""),
        Check::new(Subject::Body, Op::Contains, "Lamp"),
        Check::new(Subject::Body, Op::NotContains, "panicked at"),
        Check::new(json("$.id"), Op::Equals, "7"),
        Check::new(json("$.id"), Op::GreaterThan, "5"),
        Check::new(json("$.name"), Op::Equals, "Lamp"),
        Check::new(json("$.name"), Op::Equals, "lamp"),
        Check::new(json("$.tags[1]"), Op::Equals, "b"),
        Check::new(json("$.tags[5]"), Op::Exists, ""),
        Check::new(json("$.tags[0]"), Op::Exists, ""),
        Check::new(json("$.price"), Op::LessThan, "13"),
        Check::new(json("$.o.k"), Op::Equals, "1"),
        Check::new(json("$.n"), Op::Exists, ""),
        Check::new(json("$.nope"), Op::NotExists, ""),
        Check::new(json("$.nope"), Op::NotEquals, "x"),
        Check::new(json("$['name']"), Op::Contains, "am"),
        Check::new(
            Subject::Body,
            Op::MatchesSchema,
            r#"{"required":["id","name"]}"#,
        ),
        Check::new(Subject::Body, Op::MatchesSchema, r#"{"required":["nope"]}"#),
        Check::new(
            json("$.o"),
            Op::MatchesSchema,
            r#"{"properties":{"k":{"type":"integer"}}}"#,
        ),
        Check::new(json("$.id"), Op::MatchesSchema, r#"{"type":"string"}"#),
        Check::new(json("$.nope"), Op::MatchesSchema, "{}"),
    ]
}

#[test]
fn exported_script_and_native_checks_agree_on_every_result() {
    let checks = Checks {
        rules: rules(),
        extractors: Vec::new(),
    };
    let native = evaluate(&checks, &response()).tests;
    let effects = JsHost
        .run(&script_export(&checks), script_input())
        .expect("the exported script runs");
    let scripted: Vec<(String, bool)> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Test { name, passed } => Some((name.clone(), *passed)),
            _ => None,
        })
        .collect();
    assert_eq!(scripted.len(), native.len());
    for (rule, (script, native)) in checks.rules.iter().zip(scripted.iter().zip(&native)) {
        assert_eq!(script.0, rule.name());
        assert_eq!(script.1, native.passed, "{}", rule.name());
    }
    assert!(native.iter().any(|t| t.passed));
    assert!(native.iter().any(|t| !t.passed));
}

#[test]
fn exported_extractors_set_the_same_variables() {
    let checks = Checks {
        rules: Vec::new(),
        extractors: vec![
            Extractor::new(
                Subject::Json("$.id".into()),
                VariableScope::Environment,
                "id",
            ),
            Extractor::new(
                Subject::Json("$.name".into()),
                VariableScope::Collection,
                "name",
            ),
            Extractor::new(Subject::Status, VariableScope::Global, "code"),
            Extractor::new(
                Subject::Json("$.o".into()),
                VariableScope::Environment,
                "obj",
            ),
            Extractor::new(
                Subject::Json("$.nope".into()),
                VariableScope::Environment,
                "none",
            ),
        ],
    };
    let effects = JsHost
        .run(&script_export(&checks), script_input())
        .expect("the exported script runs");
    let env: Vec<_> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::SetEnv { name, value } => Some((name.as_str(), value.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(env, vec![("id", "7"), ("obj", "{\"k\":1}")]);
    assert!(effects.contains(&Effect::SetCollectionVar {
        name: "name".into(),
        value: "Lamp".into()
    }));
    assert!(effects.contains(&Effect::SetGlobal {
        name: "code".into(),
        value: "201".into()
    }));
    let native = evaluate(&checks, &response());
    assert_eq!(native.sets.len(), 4);
}
