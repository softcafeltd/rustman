use rustman_core::script::{Effect, ScriptHost, ScriptInput, ScriptResponse};
use rustman_js::JsHost;

fn pairs(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn pre_request(source: &str) -> Result<Vec<Effect>, String> {
    let input = ScriptInput {
        env: pairs(&[("token", "t0k"), ("host", "api.test")]),
        collection_vars: pairs(&[("region", "eu")]),
        headers: pairs(&[("Accept", "*/*")]),
        method: "GET".into(),
        url: "https://api.test/items?page=2".into(),
        body: "{\"a\":1}".into(),
        cookies: pairs(&[("sid", "abc")]),
        ..ScriptInput::default()
    };
    JsHost.run(source, input).map_err(|e| e.to_string())
}

fn test(source: &str) -> Result<Vec<Effect>, String> {
    let input = ScriptInput {
        env: pairs(&[("token", "t0k")]),
        method: "POST".into(),
        url: "https://api.test/items".into(),
        request_headers: pairs(&[("Accept", "*/*")]),
        response: Some(ScriptResponse {
            status: 201,
            reason: "Created".into(),
            time_ms: 42,
            body: "{\"id\": 7, \"name\": \"Lamp\", \"tags\": [\"a\", \"b\"]}".into(),
            headers: pairs(&[("Content-Type", "application/json"), ("X-Id", "7")]),
        }),
        ..ScriptInput::default()
    };
    JsHost.run(source, input).map_err(|e| e.to_string())
}

fn passed(effects: &[Effect]) -> Vec<(String, bool)> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Test { name, passed } => Some((name.clone(), *passed)),
            _ => None,
        })
        .collect()
}

fn logs(effects: &[Effect]) -> Vec<String> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Log(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn environment_and_collection_variables_read_and_write() {
    let effects = pre_request(
        r#"
        pm.environment.set("token", pm.environment.get("token") + "!");
        pm.environment.set("n", 5);
        pm.environment.unset("host");
        pm.collectionVariables.set("region", "us");
        pm.collectionVariables.unset("gone");
        console.log(pm.environment.has("n"), pm.collectionVariables.get("region"), pm.environment.has("host"));
        "#,
    )
    .unwrap();
    assert_eq!(
        effects,
        [
            Effect::SetEnv {
                name: "token".into(),
                value: "t0k!".into()
            },
            Effect::SetEnv {
                name: "n".into(),
                value: "5".into()
            },
            Effect::UnsetEnv("host".into()),
            Effect::SetCollectionVar {
                name: "region".into(),
                value: "us".into()
            },
            Effect::Log("true us false".into()),
        ]
    );
}

#[test]
fn variables_resolve_local_then_environment_then_collection_and_replace_in_text() {
    let effects = pre_request(
        r#"
        pm.variables.set("token", "local");
        console.log(
            pm.variables.get("token"),
            pm.variables.get("region"),
            pm.variables.get("missing"),
            pm.variables.replaceIn("https://{{host}}/{{region}}/{{nope}}")
        );
        "#,
    )
    .unwrap();
    assert_eq!(
        logs(&effects),
        ["local eu undefined https://api.test/eu/{{nope}}"]
    );
}

#[test]
fn a_pre_request_script_edits_the_request() {
    let effects = pre_request(
        r#"
        pm.request.headers.upsert({ key: "X-Trace", value: "1" });
        pm.request.headers.remove("Accept");
        pm.request.method = "post";
        pm.request.url = "https://other.test/x";
        pm.request.body.raw = "changed";
        console.log(pm.request.url.getHost(), pm.request.headers.has("accept"), pm.request.method);
        "#,
    )
    .unwrap();
    assert_eq!(
        effects,
        [
            Effect::SetHeader {
                name: "X-Trace".into(),
                value: "1".into()
            },
            Effect::RemoveHeader("Accept".into()),
            Effect::SetMethod("POST".into()),
            Effect::SetUrl("https://other.test/x".into()),
            Effect::SetBody("changed".into()),
            Effect::Log("other.test false POST".into()),
        ]
    );
}

#[test]
fn the_request_url_is_readable() {
    let effects = pre_request(
        r#"
        const url = pm.request.url;
        console.log(url.toString(), url.getHost(), url.getPath(), url.getQueryString(), pm.request.body.raw, pm.cookies.get("sid"));
        "#,
    )
    .unwrap();
    assert_eq!(
        logs(&effects),
        ["https://api.test/items?page=2 api.test /items page=2 {\"a\":1} abc"]
    );
}

#[test]
fn tests_pass_and_fail_with_their_message_logged() {
    let effects = test(
        r#"
        pm.test("status is 201", function () { pm.response.to.have.status(201); });
        pm.test("wrong", function () { pm.expect(1 + 1).to.equal(3); });
        pm.test("name", () => { pm.expect(pm.response.json().name).to.eql("Lamp"); });
        "#,
    )
    .unwrap();
    assert_eq!(
        passed(&effects),
        [
            ("status is 201".to_owned(), true),
            ("wrong".to_owned(), false),
            ("name".to_owned(), true)
        ]
    );
    assert_eq!(
        logs(&effects),
        ["Test \"wrong\" failed: expected 2 to equal 3"]
    );
}

#[test]
fn the_response_is_readable() {
    let effects = test(
        r#"
        console.log(
            pm.response.code, pm.response.status, pm.response.responseTime,
            pm.response.headers.get("x-id"), pm.response.text().length,
            pm.response.json().tags.length, pm.request.method, pm.request.headers.get("accept")
        );
        pm.test("header", () => pm.response.to.have.header("Content-Type", "application/json"));
        pm.test("ok", () => pm.response.to.be.ok);
        pm.test("not found", () => pm.response.to.be.notFound);
        pm.test("reason", () => pm.response.to.have.status("Created"));
        pm.test("json", () => pm.response.to.have.jsonBody("tags[1]", "b"));
        "#,
    )
    .unwrap();
    assert_eq!(logs(&effects)[0], "201 Created 42 7 45 2 POST */*");
    assert_eq!(
        passed(&effects),
        [
            ("header".to_owned(), true),
            ("ok".to_owned(), true),
            ("not found".to_owned(), false),
            ("reason".to_owned(), true),
            ("json".to_owned(), true),
        ]
    );
}

#[test]
fn chai_style_assertions_cover_the_common_forms() {
    let effects = test(
        r#"
        const body = pm.response.json();
        const check = (name, fn) => pm.test(name, fn);
        check("equal", () => pm.expect(body.id).to.equal(7));
        check("not equal", () => pm.expect(body.id).to.not.equal(8));
        check("deep", () => pm.expect(body.tags).to.deep.equal(["a", "b"]));
        check("eql", () => pm.expect({ a: [1] }).to.eql({ a: [1] }));
        check("a type", () => pm.expect(body.name).to.be.a("string"));
        check("an array", () => pm.expect(body.tags).to.be.an("array"));
        check("include string", () => pm.expect("hello world").to.include("lo w"));
        check("include array", () => pm.expect(body.tags).to.include("b"));
        check("contain", () => pm.expect(body.tags).to.contain("a"));
        check("property", () => pm.expect(body).to.have.property("name", "Lamp"));
        check("property chain", () => pm.expect(body).to.have.property("tags").that.is.an("array"));
        check("above below", () => pm.expect(5).to.be.above(3).and.below(9));
        check("within", () => pm.expect(5).to.be.within(1, 10));
        check("length", () => pm.expect(body.tags).to.have.lengthOf(2));
        check("length call", () => pm.expect(body.tags).to.have.length(2));
        check("length chain", () => pm.expect(body.tags).to.have.length.above(1));
        check("exist", () => pm.expect(body.id).to.exist);
        check("ok", () => pm.expect("x").to.be.ok);
        check("true false", () => { pm.expect(true).to.be.true; pm.expect(false).to.be.false; });
        check("null undefined", () => { pm.expect(null).to.be.null; pm.expect(undefined).to.be.undefined; });
        check("empty", () => { pm.expect([]).to.be.empty; pm.expect("").to.be.empty; pm.expect({}).to.be.empty; });
        check("match", () => pm.expect("abc123").to.match(/\d+/));
        check("keys", () => pm.expect({ a: 1, b: 2 }).to.have.all.keys("a", "b"));
        check("oneOf", () => pm.expect(2).to.be.oneOf([1, 2, 3]));
        check("closeTo", () => pm.expect(1.01).to.be.closeTo(1, 0.1));
        check("fails", () => pm.expect(body.tags).to.have.lengthOf(5));
        check("not include fails", () => pm.expect("abc").to.not.include("b"));
        "#,
    )
    .unwrap();
    let results = passed(&effects);
    let failed: Vec<&str> = results
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        failed,
        ["fails", "not include fails"],
        "{results:?}\n{:?}",
        logs(&effects)
    );
}

#[test]
fn legacy_postman_globals_still_work() {
    let effects = test(
        r#"
        postman.setEnvironmentVariable("seen", responseCode.code);
        tests["created"] = responseCode.code === 201;
        tests["has body"] = responseBody.length > 0;
        var data = JSON.parse(responseBody);
        tests["id"] = data.id === 7;
        "#,
    )
    .unwrap();
    assert!(effects.contains(&Effect::SetEnv {
        name: "seen".into(),
        value: "201".into()
    }));
    assert_eq!(
        passed(&effects),
        [
            ("created".to_owned(), true),
            ("has body".to_owned(), true),
            ("id".to_owned(), true)
        ]
    );
}

#[test]
fn unsupported_apis_warn_and_the_script_goes_on() {
    let effects = pre_request(
        r#"
        pm.sendRequest("https://x.test", function (err, res) { console.log("callback", err.message); });
        console.log("after");
        "#,
    )
    .unwrap();
    let logs = logs(&effects);
    assert!(
        logs.iter()
            .any(|l| l == "pm.sendRequest is not supported and was ignored"),
        "{logs:?}"
    );
    assert!(
        logs.iter()
            .any(|l| l.starts_with("callback pm.sendRequest is not available")),
        "{logs:?}"
    );
    assert_eq!(logs.last().unwrap(), "after");
}

#[test]
fn flow_control_calls_become_effects() {
    let effects = pre_request(
        r#"
        pm.execution.setNextRequest("other");
        postman.setNextRequest(null);
        pm.execution.setNextRequest(7);
        pm.execution.skipRequest();
        "#,
    )
    .unwrap();
    assert_eq!(
        effects,
        [
            Effect::NextRequest(Some("other".into())),
            Effect::NextRequest(None),
            Effect::NextRequest(Some("7".into())),
            Effect::SkipRequest,
        ]
    );
}

#[test]
fn console_formats_values() {
    let effects =
        pre_request(r#"console.info("a", 1, {x: [1, 2]}, null, undefined, true);"#).unwrap();
    assert_eq!(logs(&effects), ["a 1 {\"x\":[1,2]} null undefined true"]);
}

#[test]
fn errors_name_the_problem() {
    let thrown = pre_request("throw new Error('boom');").unwrap_err();
    assert!(thrown.contains("boom"), "{thrown}");
    let syntax = pre_request("let = ;").unwrap_err();
    assert!(!syntax.is_empty());
    let reference = pre_request("missingFunction();").unwrap_err();
    assert!(reference.contains("missingFunction"), "{reference}");
    let require = pre_request("require('lodash');").unwrap_err();
    assert!(require.contains("not supported"), "{require}");
}

#[test]
fn a_runaway_loop_is_stopped_by_the_limit() {
    let started = std::time::Instant::now();
    let error = pre_request("while (true) {}").unwrap_err();
    assert!(!error.is_empty());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(25),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn runaway_recursion_is_an_error_not_a_crash() {
    let error = pre_request("function f() { return f() + 1; } f();").unwrap_err();
    assert!(!error.is_empty());
}

#[test]
fn a_typical_script_runs_well_inside_the_time_budget() {
    let source = r#"
        const body = JSON.parse(JSON.stringify({ items: Array.from({ length: 200 }, (_, i) => ({ id: i, price: i * 1.5 })) }));
        const total = body.items.reduce((sum, i) => sum + i.price, 0);
        pm.environment.set("total", String(total));
        pm.test("sum", () => pm.expect(total).to.be.above(1000));
    "#;
    let started = std::time::Instant::now();
    let effects = test(source).unwrap();
    assert_eq!(passed(&effects), [("sum".to_owned(), true)]);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn btoa_and_atob_round_trip_like_a_browsers() {
    let effects = pre_request(
        r#"
        console.log(btoa("ada:pw"), btoa("a"), btoa("ab"), btoa(""), atob("YWRhOnB3"), atob("YQ=="), atob(btoa("round trip!")));
        "#,
    )
    .unwrap();
    assert_eq!(logs(&effects), ["YWRhOnB3 YQ== YWI=  ada:pw a round trip!"]);
}

fn computed(expression: &str) -> String {
    let source = format!("pm.environment.set('out', String({expression}));");
    let effects = pre_request(&source).unwrap_or_else(|e| panic!("{expression}: {e}"));
    effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::SetEnv { name, value } if name == "out" => Some(value),
            _ => None,
        })
        .expect("the script set `out`")
}

#[test]
fn crypto_js_hashes_and_encodes_like_the_library() {
    assert_eq!(
        computed("CryptoJS.SHA256('abc')"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        computed("CryptoJS.SHA256('abc').toString(CryptoJS.enc.Base64)"),
        "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
    );
    assert_eq!(
        computed(
            "require('crypto-js').HmacSHA256('The quick brown fox jumps over the lazy dog', 'key')"
        ),
        "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
    );
    assert_eq!(
        computed("CryptoJS.MD5('h\u{e9}llo \u{20ac}\u{1f600}')"),
        "4e2a2b927c97e95b189b57bcf55c3803"
    );
    assert_eq!(
        computed("CryptoJS.SHA1('abc')"),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
}

#[test]
fn crypto_js_encoders_round_trip() {
    assert_eq!(
        computed("CryptoJS.enc.Base64.stringify(CryptoJS.enc.Utf8.parse('Man'))"),
        "TWFu"
    );
    assert_eq!(
        computed("CryptoJS.enc.Utf8.stringify(CryptoJS.enc.Base64.parse('TWFu'))"),
        "Man"
    );
    assert_eq!(
        computed("CryptoJS.enc.Hex.parse('fbfffe').toString(CryptoJS.enc.Base64url)"),
        "-__-"
    );
    assert_eq!(
        computed("CryptoJS.enc.Hex.parse('0b0b').concat(CryptoJS.enc.Hex.parse('0c'))"),
        "0b0b0c"
    );
    assert_eq!(
        computed("CryptoJS.enc.Utf8.parse('abcd').words[0]"),
        "1633837924"
    );
    assert_eq!(computed("CryptoJS.enc.Hex.parse('0b0b').sigBytes"), "2");
}

#[test]
fn crypto_js_features_without_a_port_say_so() {
    let error = pre_request("CryptoJS.AES.encrypt('a', 'b');").unwrap_err();
    assert!(error.contains("CryptoJS.AES is not supported"), "{error}");
    let wrong = pre_request("CryptoJS.SHA256(5);").unwrap_err();
    assert!(wrong.contains("string or a WordArray"), "{wrong}");
}

#[test]
fn uuid_v4_makes_valid_distinct_ids() {
    assert_eq!(
        computed("require('uuid').validate(require('uuid').v4())"),
        "true"
    );
    assert_eq!(
        computed("require('uuid').v4() === require('uuid').v4()"),
        "false"
    );
    assert_eq!(computed("require('uuid').validate('nope')"), "false");
}

#[test]
fn require_names_what_it_does_support() {
    let error = pre_request("require('lodash');").unwrap_err();
    assert!(
        error.contains("crypto-js") && error.contains("uuid"),
        "{error}"
    );
}

#[test]
fn native_helpers_are_not_visible_to_scripts() {
    assert_eq!(
        computed("typeof __digest + typeof __hmac + typeof __uuid4"),
        "undefinedundefinedundefined"
    );
}

#[test]
fn globals_read_the_input_and_report_their_changes() {
    let input = ScriptInput {
        globals: pairs(&[("tenant", "acme"), ("gone", "x")]),
        ..ScriptInput::default()
    };
    let effects = JsHost
        .run(
            r#"
            console.log(pm.globals.get("tenant"), pm.variables.get("tenant"), globals.tenant);
            pm.globals.set("region", "eu");
            pm.globals.unset("gone");
            postman.setGlobalVariable("legacy", 1);
            "#,
            input,
        )
        .unwrap();
    assert_eq!(
        effects,
        [
            Effect::Log("acme acme acme".into()),
            Effect::SetGlobal {
                name: "region".into(),
                value: "eu".into()
            },
            Effect::UnsetGlobal("gone".into()),
            Effect::SetGlobal {
                name: "legacy".into(),
                value: "1".into()
            },
        ]
    );
}

#[test]
fn iteration_data_and_info_reach_the_script_and_win_over_the_environment() {
    use rustman_core::iteration::Iteration;
    let input = ScriptInput {
        env: pairs(&[("user", "from-env")]),
        iteration: Some(Iteration {
            index: 1,
            count: 3,
            data: pairs(&[("user", "bob"), ("age", "41")]),
        }),
        ..ScriptInput::default()
    };
    let source = "console.log(pm.info.iteration, pm.info.iterationCount, pm.iterationData.get('user'),         pm.iterationData.has('nope'), pm.variables.get('user'), pm.environment.get('user'),         JSON.stringify(pm.iterationData.toObject()), typeof pm.iterationData.set);";
    let effects = JsHost.run(source, input).unwrap();
    assert_eq!(
        effects,
        vec![Effect::Log(
            "1 3 bob false bob from-env {\"user\":\"bob\",\"age\":\"41\"} undefined".into()
        )]
    );
}

#[test]
fn without_a_data_file_info_reports_one_pass_and_the_data_is_empty() {
    let effects = pre_request(
        "console.log(pm.info.iteration, pm.info.iterationCount, pm.iterationData.has('x'));",
    )
    .unwrap();
    assert_eq!(effects, vec![Effect::Log("0 1 false".into())]);
}
