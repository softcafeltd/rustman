//! Script idioms that Postman collections in the wild use, written out from
//! Postman's own documentation and the common public collection patterns.
//! They are hand-written, not exported from real collections, so they show
//! what the engine handles and say nothing about scripts nobody wrote here.

use rustman_core::script::{Effect, ScriptHost, ScriptInput, ScriptResponse};
use rustman_js::JsHost;

fn pairs(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn pre_input() -> ScriptInput {
    ScriptInput {
        env: pairs(&[
            ("token", "t0k"),
            ("host", "api.test"),
            ("secret", "s3cret"),
            ("base_url", "https://api.test"),
        ]),
        collection_vars: pairs(&[("region", "eu")]),
        headers: pairs(&[("Accept", "*/*"), ("Content-Type", "application/json")]),
        method: "POST".into(),
        url: "https://api.test/v1/orders?page=2&limit=10".into(),
        body: "{\"sku\":\"A-1\",\"qty\":2}".into(),
        cookies: pairs(&[("sid", "abc")]),
        ..ScriptInput::default()
    }
}

fn test_input() -> ScriptInput {
    ScriptInput {
        env: pairs(&[("token", "t0k"), ("base_url", "https://api.test")]),
        method: "POST".into(),
        url: "https://api.test/v1/orders".into(),
        request_headers: pairs(&[("Accept", "*/*")]),
        response: Some(ScriptResponse {
            messages: Vec::new(),
            status: 201,
            reason: "Created".into(),
            time_ms: 42,
            timings: None,
            body: r#"{
                "id": 7, "name": "Lamp", "price": 19.5, "tags": ["home", "light"],
                "owner": { "id": 3, "email": "ada@example.test" },
                "access_token": "abc.def.ghi", "expires_in": 3600,
                "items": [{ "sku": "A-1", "qty": 2 }, { "sku": "B-2", "qty": 1 }]
            }"#
            .into(),
            headers: pairs(&[
                ("Content-Type", "application/json; charset=utf-8"),
                ("X-Request-Id", "req-7"),
                ("Cache-Control", "no-cache"),
            ]),
        }),
        ..ScriptInput::default()
    }
}

fn run(source: &str, input: ScriptInput) -> Result<Vec<Effect>, String> {
    JsHost.run(source, input).map_err(|e| e.to_string())
}

fn assert_all_tests_pass(name: &str, source: &str) {
    let effects = run(source, test_input()).unwrap_or_else(|e| panic!("{name}: {e}"));
    let results: Vec<(&str, bool)> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::Test { name, passed } => Some((name.as_str(), *passed)),
            _ => None,
        })
        .collect();
    assert!(!results.is_empty(), "{name}: no test ran");
    for (test, passed) in &results {
        assert!(passed, "{name}: test {test:?} failed; effects: {effects:?}");
    }
}

fn find_env(effects: &[Effect], key: &str) -> Option<String> {
    effects.iter().rev().find_map(|e| match e {
        Effect::SetEnv { name, value } if name == key => Some(value.clone()),
        _ => None,
    })
}

#[test]
fn login_stores_the_access_token_for_later_requests() {
    let effects = run(
        r#"
        const jsonData = pm.response.json();
        pm.environment.set("access_token", jsonData.access_token);
        pm.environment.set("token_expires_at", Date.now() + jsonData.expires_in * 1000);
        pm.collectionVariables.set("user_id", jsonData.owner.id);
        "#,
        test_input(),
    )
    .unwrap();
    assert_eq!(
        find_env(&effects, "access_token").as_deref(),
        Some("abc.def.ghi")
    );
    assert!(find_env(&effects, "token_expires_at").is_some());
    assert!(effects.contains(&Effect::SetCollectionVar {
        name: "user_id".into(),
        value: "3".into()
    }));
}

#[test]
fn a_pre_request_script_adds_a_bearer_header_and_a_timestamp() {
    let effects = run(
        r#"
        pm.request.headers.add({ key: "Authorization", value: `Bearer ${pm.environment.get("token")}` });
        pm.request.headers.upsert({ key: "X-Timestamp", value: new Date().toISOString() });
        pm.request.headers.remove("Accept");
        pm.variables.set("nonce", Math.random().toString(36).substring(2, 10));
        "#,
        pre_input(),
    )
    .unwrap();
    assert!(effects.contains(&Effect::SetHeader {
        name: "Authorization".into(),
        value: "Bearer t0k".into()
    }));
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::SetHeader { name, .. } if name == "X-Timestamp"))
    );
    assert!(effects.contains(&Effect::RemoveHeader("Accept".into())));
}

#[test]
fn a_request_signature_with_crypto_js_matches_the_known_vector() {
    let effects = run(
        r#"
        const CryptoJS = require("crypto-js");
        const message = pm.request.method + "\n" + pm.request.url.toString();
        const signature = CryptoJS.HmacSHA256("The quick brown fox jumps over the lazy dog", "key").toString(CryptoJS.enc.Hex);
        const digest = CryptoJS.SHA256(message).toString();
        pm.environment.set("signature", signature);
        pm.environment.set("digest_length", digest.length);
        pm.environment.set("basic", CryptoJS.enc.Base64.stringify(CryptoJS.enc.Utf8.parse("ada:pw")));
        "#,
        pre_input(),
    )
    .unwrap();
    assert_eq!(
        find_env(&effects, "signature").as_deref(),
        Some("f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8")
    );
    assert_eq!(find_env(&effects, "digest_length").as_deref(), Some("64"));
    assert_eq!(find_env(&effects, "basic").as_deref(), Some("YWRhOnB3"));
}

#[test]
fn a_uuid_is_generated_with_the_uuid_module() {
    let effects = run(
        r#"
        const { v4: uuidv4 } = require("uuid");
        pm.environment.set("idempotency_key", uuidv4());
        "#,
        pre_input(),
    )
    .unwrap();
    assert_eq!(
        find_env(&effects, "idempotency_key").map(|k| k.len()),
        Some(36)
    );
}

#[test]
fn the_documented_response_tests_pass() {
    assert_all_tests_pass(
        "status and body",
        r#"
        pm.test("Status code is 201", function () { pm.response.to.have.status(201); });
        pm.test("Status code name has string", function () { pm.response.to.have.status("Created"); });
        pm.test("Response time is less than 200ms", function () { pm.expect(pm.response.responseTime).to.be.below(200); });
        pm.test("Content-Type is present", function () { pm.response.to.have.header("Content-Type"); });
        pm.test("Content-Type is json", function () {
            pm.expect(pm.response.headers.get("Content-Type")).to.include("application/json");
        });
        pm.test("Body matches string", function () { pm.expect(pm.response.text()).to.include("Lamp"); });
        pm.test("Is created", () => pm.response.to.be.success || pm.response.to.have.status(201));
        "#,
    );
}

#[test]
fn json_body_tests_cover_the_chai_forms_collections_use() {
    assert_all_tests_pass(
        "json body",
        r#"
        const jsonData = pm.response.json();
        pm.test("id is a number", () => { pm.expect(jsonData.id).to.be.a("number"); });
        pm.test("name", () => { pm.expect(jsonData.name).to.eql("Lamp"); });
        pm.test("price", () => { pm.expect(jsonData.price).to.be.closeTo(19.5, 0.01); });
        pm.test("tags", () => { pm.expect(jsonData.tags).to.be.an("array").that.includes("home"); });
        pm.test("tags length", () => { pm.expect(jsonData.tags).to.have.lengthOf(2); });
        pm.test("owner shape", () => { pm.expect(jsonData.owner).to.have.property("email"); });
        pm.test("owner keys", () => { pm.expect(jsonData.owner).to.have.all.keys("id", "email"); });
        pm.test("email format", () => { pm.expect(jsonData.owner.email).to.match(/^[^@]+@[^@]+$/); });
        pm.test("every item has a sku", () => { jsonData.items.forEach(i => pm.expect(i).to.have.property("sku")); });
        pm.test("status oneOf", () => { pm.expect(pm.response.code).to.be.oneOf([200, 201, 202]); });
        pm.test("not empty", () => { pm.expect(jsonData).to.not.be.empty; });
        pm.test("destructuring and spread", () => {
            const { id, name, ...rest } = jsonData;
            pm.expect(id).to.equal(7);
            pm.expect(Object.keys(rest)).to.include("tags");
            pm.expect(jsonData.missing?.deep ?? "fallback").to.equal("fallback");
        });
        pm.test("array helpers", () => {
            const total = jsonData.items.map(i => i.qty).reduce((a, b) => a + b, 0);
            pm.expect(total).to.equal(3);
            pm.expect(jsonData.items.find(i => i.sku === "B-2").qty).to.equal(1);
            pm.expect(jsonData.items.some(i => i.qty > 1)).to.be.true;
        });
        "#,
    );
}

#[test]
fn the_legacy_postman_object_still_works() {
    let effects = run(
        r#"
        var data = JSON.parse(responseBody);
        tests["Status code is 201"] = responseCode.code === 201;
        tests["Has id"] = data.id !== undefined;
        postman.setEnvironmentVariable("order_id", data.id);
        postman.setGlobalVariable("last_order", data.name);
        "#,
        test_input(),
    )
    .unwrap();
    assert_eq!(find_env(&effects, "order_id").as_deref(), Some("7"));
    let passed = effects
        .iter()
        .filter(|e| matches!(e, Effect::Test { passed: true, .. }))
        .count();
    assert_eq!(passed, 2);
}

#[test]
fn request_and_environment_introspection_reads_what_postman_would() {
    let effects = run(
        r#"
        const url = pm.request.url.toString();
        console.log(pm.request.method, url);
        console.log(pm.request.headers.get("Content-Type"));
        console.log(pm.environment.replaceIn("{{base_url}}/v1/{{host}}"));
        console.log(pm.variables.replaceIn("{{region}}-{{token}}"));
        console.log(pm.info.requestName !== undefined, pm.info.eventName);
        console.log(JSON.stringify(JSON.parse(pm.request.body.raw)));
        console.log(pm.cookies.get("sid"), pm.cookies.has("sid"));
        console.log(atob(btoa("round")), encodeURIComponent("a b&c"), decodeURIComponent("%C3%A9"));
        "#,
        pre_input(),
    )
    .unwrap();
    let logs: Vec<&str> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::Log(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(logs[0], "POST https://api.test/v1/orders?page=2&limit=10");
    assert_eq!(logs[1], "application/json");
    assert_eq!(logs[2], "https://api.test/v1/api.test");
    assert_eq!(logs[3], "eu-t0k");
    assert_eq!(logs[5], r#"{"sku":"A-1","qty":2}"#);
    assert_eq!(logs[6], "abc true");
    assert_eq!(logs[7], "round a%20b%26c é");
}

#[test]
fn a_body_is_rewritten_from_a_script() {
    let effects = run(
        r#"
        const body = JSON.parse(pm.request.body.raw);
        body.timestamp = 1700000000;
        body.qty = body.qty * 2;
        pm.request.body.raw = JSON.stringify(body);
        "#,
        pre_input(),
    )
    .unwrap();
    assert!(effects.contains(&Effect::SetBody(
        r#"{"sku":"A-1","qty":4,"timestamp":1700000000}"#.into()
    )));
}

#[test]
fn unsupported_libraries_fail_with_a_message_that_names_them() {
    for module in [
        "lodash",
        "moment",
        "cheerio",
        "xml2js",
        "atob",
        "chai",
        "postman-collection",
    ] {
        let error = run(&format!("require('{module}');"), pre_input()).unwrap_err();
        assert!(
            error.contains(module) && error.contains("not supported"),
            "{module}: {error}"
        );
    }
}

#[test]
fn unsupported_globals_do_not_pass_silently() {
    for (source, needle) in [
        ("_.map([1], x => x);", "_"),
        ("moment().format();", "moment"),
        ("new URL('https://a.test');", "URL"),
        ("Buffer.from('a');", "Buffer"),
        ("setTimeout(() => {}, 1);", "setTimeout"),
    ] {
        let error = run(source, pre_input()).unwrap_err();
        assert!(error.contains(needle), "{source}: {error}");
    }
}

#[test]
fn scripts_may_declare_names_the_legacy_api_also_uses() {
    let effects = run(
        r#"
        const CryptoJS = require("crypto-js");
        const request = pm.request;
        const environment = pm.environment;
        let globals = pm.globals;
        const responseBody = pm.response.text();
        const tests = [];
        const postman = "mine";
        environment.set("seen", request.method + CryptoJS.MD5("a").toString().length);
        pm.test("body", () => pm.expect(responseBody).to.include("Lamp"));
        "#,
        test_input(),
    )
    .unwrap();
    assert_eq!(find_env(&effects, "seen").as_deref(), Some("POST32"));
    assert!(effects.contains(&Effect::Test {
        name: "body".into(),
        passed: true
    }));
}
