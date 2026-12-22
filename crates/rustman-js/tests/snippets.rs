use rustman_core::script::{Effect, ScriptHost, ScriptInput, ScriptResponse};
use rustman_core::script_snippets::SNIPPETS;
use rustman_js::JsHost;

fn pairs(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn pre_request_input() -> ScriptInput {
    ScriptInput {
        env: pairs(&[("access_token", "t0k")]),
        headers: pairs(&[("Content-Type", "application/json")]),
        method: "POST".into(),
        url: "https://api.test/v1/orders".into(),
        body: "{\"sku\":\"A-1\"}".into(),
        ..ScriptInput::default()
    }
}

fn post_response_input() -> ScriptInput {
    ScriptInput {
        env: pairs(&[("access_token", "t0k")]),
        method: "POST".into(),
        url: "https://api.test/v1/orders".into(),
        request_headers: pairs(&[("Accept", "*/*")]),
        response: Some(ScriptResponse {
            messages: Vec::new(),
            status: 200,
            reason: "OK".into(),
            time_ms: 42,
            timings: None,
            body: "{\"id\": 7, \"access_token\": \"abc\"}".into(),
            headers: pairs(&[("Content-Type", "application/json")]),
        }),
        ..ScriptInput::default()
    }
}

fn env_value(effects: &[Effect], name: &str) -> Option<String> {
    effects.iter().rev().find_map(|effect| match effect {
        Effect::SetEnv { name: n, value } if n == name => Some(value.clone()),
        _ => None,
    })
}

#[test]
fn every_snippet_runs_in_each_phase_it_claims() {
    for snippet in SNIPPETS {
        if snippet.phase.runs_before_request() {
            JsHost
                .run(snippet.code, pre_request_input())
                .unwrap_or_else(|e| panic!("{} (pre-request): {e}", snippet.title));
        }
        if snippet.phase.runs_after_response() {
            let effects = JsHost
                .run(snippet.code, post_response_input())
                .unwrap_or_else(|e| panic!("{} (post-response): {e}", snippet.title));
            for effect in &effects {
                if let Effect::Test { name, passed } = effect {
                    assert!(passed, "{}: test {name:?} failed", snippet.title);
                }
            }
        }
    }
}

#[test]
fn the_uuid_and_date_snippets_produce_the_documented_values() {
    let run = |title: &str| {
        let snippet = SNIPPETS.iter().find(|s| s.title == title).unwrap();
        JsHost.run(snippet.code, pre_request_input()).unwrap()
    };

    let uuid = env_value(&run("Generate a UUID"), "request_id").unwrap();
    assert_eq!(uuid.len(), 36);
    assert_eq!(uuid.matches('-').count(), 4);

    let now = run("Current date and time");
    let iso = env_value(&now, "now_iso").unwrap();
    assert!(
        iso.len() == 24 && iso.ends_with('Z') && iso.contains('T'),
        "{iso}"
    );
    assert!(env_value(&now, "now_ms").unwrap().parse::<u64>().unwrap() > 1_600_000_000_000);

    let tomorrow = env_value(&run("A date relative to today"), "tomorrow").unwrap();
    assert_eq!(tomorrow.len(), 10);
    assert_eq!(tomorrow.matches('-').count(), 2);
}

#[test]
fn the_variable_snippets_set_what_they_say() {
    let find = |title: &str| SNIPPETS.iter().find(|s| s.title == title).unwrap();

    let before = JsHost
        .run(
            find("Set a variable before the request").code,
            pre_request_input(),
        )
        .unwrap();
    assert!(env_value(&before, "order_ref").unwrap().starts_with("ORD-"));

    let after = JsHost
        .run(
            find("Set a variable after getting the response").code,
            post_response_input(),
        )
        .unwrap();
    assert_eq!(env_value(&after, "order_id").as_deref(), Some("7"));

    let token = JsHost
        .run(
            find("Save an access token from the response").code,
            post_response_input(),
        )
        .unwrap();
    assert_eq!(env_value(&token, "access_token").as_deref(), Some("abc"));
}
