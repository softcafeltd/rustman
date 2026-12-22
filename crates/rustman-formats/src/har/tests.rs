use rustman_core::batch::Outcome;
use rustman_core::capture::{Capture, CaptureTimings, CapturedBody};
use rustman_core::domain::collection::SavedRequest;
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::history::HistoryEntry;
use rustman_core::domain::model::Request;
use rustman_core::domain::request::{AuthType, BodyType, FormField, FormFieldType, KeyValue};
use serde_json::Value;

use super::*;
use crate::import::{ExportOptions, import_collection};
use crate::report::Entry;

const EVERYTHING: HarOptions = HarOptions {
    skip_repeats: false,
    skip_static: false,
};
const WITH_SECRETS: ExportOptions = ExportOptions {
    include_secrets: true,
};

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn requests(text: &str, options: HarOptions) -> Vec<SavedRequest> {
    import(text, options)
        .unwrap()
        .collections
        .remove(0)
        .requests
}

fn names(requests: &[SavedRequest]) -> Vec<&str> {
    requests.iter().map(|r| r.name.as_str()).collect()
}

fn header<'a>(request: &'a SavedRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|row| row.key.eq_ignore_ascii_case(name))
        .map(|row| row.value.as_str())
}

/// The requests without the ids each import makes up.
fn content(requests: &[SavedRequest]) -> Vec<Value> {
    fn drop_ids(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.remove("id");
                map.remove("collection_id");
                map.values_mut().for_each(drop_ids);
            }
            Value::Array(items) => items.iter_mut().for_each(drop_ids),
            _ => {}
        }
    }
    requests
        .iter()
        .map(|request| {
            let mut value = serde_json::to_value(request).unwrap();
            drop_ids(&mut value);
            value
        })
        .collect()
}

#[test]
fn a_chrome_file_imports_its_calls_without_static_files_and_repeats() {
    let outcome = import_collection(&fixture("chrome.har")).unwrap();
    assert_eq!(
        outcome.warnings,
        [
            "1 repeated call left out",
            "1 static file left out (images, styles, scripts, fonts)",
            "2 entries left out Rustman can't send (another method, or not http)",
        ]
    );
    let imported = &outcome.collections[0];
    assert_eq!(imported.collection.name, "shop.example.test (HAR)");
    let calls = &imported.requests;
    assert_eq!(
        names(calls),
        [
            "GET /cart",
            "GET /v1/items",
            "POST /v1/items",
            "POST /login"
        ]
    );
    let sent: Vec<&str> = calls[0].headers.iter().map(|h| h.key.as_str()).collect();
    assert_eq!(sent, ["accept", "sec-fetch-mode"]);
    assert_eq!(calls[1].params.len(), 2);
    assert_eq!(calls[1].params[1].value, "a b");
    assert_eq!(calls[2].body, "{\"name\":\"Café\",\"n\":2}");
    assert_eq!(calls[2].body_type, BodyType::Json);
    assert_eq!(calls[3].body_type, BodyType::UrlEncoded);
    assert_eq!(calls[3].form_data_fields[1].value, "a b&c");
    assert_eq!(
        requests(&fixture("chrome.har"), EVERYTHING).len(),
        6,
        "both kinds are kept when asked for"
    );
}

#[test]
fn a_firefox_file_imports_with_its_cookies_and_multipart_body() {
    let calls = requests(&fixture("firefox.har"), HarOptions::default());
    assert_eq!(names(&calls), ["GET /api/users", "POST /api/avatars"]);
    assert_eq!(header(&calls[0], "cookie"), Some("session=s1; theme=dark"));
    assert_eq!(header(&calls[0], "host"), None);
    assert_eq!(
        calls[0].url,
        "http://admin.example.test:8080/api/users?active"
    );
    assert!(calls[1].body.contains("name=\"note\""));
    assert!(
        header(&calls[1], "content-type")
            .unwrap()
            .contains("boundary")
    );
}

#[test]
fn an_export_imports_again_as_the_same_requests() {
    for name in ["chrome.har", "firefox.har"] {
        let first = requests(&fixture(name), EVERYTHING);
        let calls: Vec<Capture> = first.iter().map(|r| sent(&r.resolve(None))).collect();
        let again = requests(&export(&calls, WITH_SECRETS), EVERYTHING);
        assert_eq!(content(&again), content(&first), "{name}");
    }
}

#[test]
fn a_binary_body_and_form_params_survive_the_trip() {
    let mut call = Capture {
        method: "PUT".into(),
        url: "https://a.test/blob".into(),
        ..Capture::default()
    };
    call.request_body.add(&[0xFF, 0x00, 0x10], 10);
    let back = requests(&export(&[call], WITH_SECRETS), EVERYTHING);
    assert_eq!(back[0].binary_file.file_data.as_deref(), Some("/wAQ"));

    let params = |mime_type: &str| {
        format!(
            r#"{{"log":{{"entries":[{{"request":{{"method":"POST","url":"https://a.test/","postData":{{"mimeType":"{mime_type}","params":[{{"name":"a","value":"1 & 2"}},{{"name":"f","value":"x","fileName":"f.txt","contentType":"text/plain"}}]}}}}}}]}}}}"#
        )
    };
    let form = &requests(&params("application/x-www-form-urlencoded"), EVERYTHING)[0];
    assert_eq!(form.form_data_fields[0].value, "1 & 2");
    let multipart = &requests(&params("multipart/form-data"), EVERYTHING)[0];
    assert!(
        multipart
            .body
            .contains("filename=\"f.txt\"\r\nContent-Type: text/plain\r\n\r\nx")
    );
    assert!(
        header(multipart, "content-type")
            .unwrap()
            .contains("boundary=")
    );
}

#[test]
fn secrets_are_masked_unless_asked_for() {
    let mut call = Capture {
        started_at: 1_700_000_000_123,
        method: "POST".into(),
        url: "https://ada:pw-secret@a.test/x?token=url-secret&page=2".into(),
        request_headers: vec![
            ("authorization".into(), "Bearer head-secret".into()),
            ("Cookie".into(), "s=cookie-secret".into()),
            (
                "Referer".into(),
                "https://a.test/?api_key=ref-secret".into(),
            ),
            ("Content-Type".into(), "application/json".into()),
            ("X-Kept".into(), "kept-header".into()),
        ],
        status: Some(200),
        response_headers: vec![("set-cookie".into(), "s=set-secret".into())],
        timings: CaptureTimings {
            wait_ms: 5,
            total_ms: 7,
        },
        ..Capture::default()
    };
    call.request_body
        .add(br#"{"password":"body-secret","page":"kept-field"}"#, 1000);
    call.response_body.add(b"cut-secret and more", 10);
    let mut form = call.clone();
    form.request_headers = vec![(
        "Content-Type".into(),
        "application/x-www-form-urlencoded".into(),
    )];
    form.request_body = CapturedBody::default();
    form.request_body
        .add(b"password=form-secret&q=kept-param", 1000);

    let masked = export(&[call.clone(), form.clone()], ExportOptions::default());
    assert!(!masked.contains("secret"), "{masked}");
    for kept in ["kept-header", "kept-field", "kept-param", "page=2", "***"] {
        assert!(masked.contains(kept), "{kept}: {masked}");
    }
    let all = export(&[call, form], WITH_SECRETS);
    for secret in [
        "pw", "url", "head", "cookie", "ref", "body", "form", "set", "cut",
    ] {
        assert!(all.contains(&format!("{secret}-secret")), "{secret}");
    }
    let file: Value = serde_json::from_str(&all).unwrap();
    let entry = &file["log"]["entries"][0];
    assert_eq!(entry["startedDateTime"], "2023-11-14T22:13:20.123Z");
    assert_eq!(entry["time"], 7);
    assert_eq!(entry["timings"]["receive"], 2);
    assert_eq!(
        entry["response"]["content"]["comment"],
        "10 of 19 bytes are in this file"
    );
}

#[test]
fn a_history_entry_is_exported_as_it_was_sent() {
    let mut request = SavedRequest::new_in(String::new(), "r".into());
    request.url = "{{base}}/items".into();
    request.auth_type = AuthType::Bearer;
    request.bearer_token = "t-1".into();
    request.body_type = BodyType::Multipart;
    request.form_data_fields = vec![FormField {
        id: "f".into(),
        key: "file".into(),
        value: String::new(),
        field_type: FormFieldType::File,
        enabled: true,
        file_name: Some("a.txt".into()),
        file_data: Some("aGk=".into()),
        mime_type: None,
        description: String::new(),
    }];
    request.headers = vec![KeyValue {
        key: "X-A".into(),
        value: "1".into(),
        ..KeyValue::new_empty()
    }];
    let request = SavedRequest::from(Request::from(request));
    let mut entry = HistoryEntry::new(request, 201, 40);
    entry.timestamp = 1_000_040;
    let env = AppEnvironment {
        variables: [("base".to_owned(), "https://a.test".to_owned())].into(),
        ..AppEnvironment::default()
    };
    let call = from_history(&entry, Some(&env));
    assert_eq!(call.url, "https://a.test/items");
    assert_eq!((call.started_at, call.status), (1_000_000, Some(201)));
    assert!(
        call.request_headers
            .contains(&("Authorization".into(), "Bearer t-1".into()))
    );
    let body = String::from_utf8(call.request_body.bytes).unwrap();
    assert!(body.contains("filename=\"a.txt\"") && body.contains("\r\n\r\nhi\r\n"));
}

#[test]
fn a_run_is_exported_without_what_was_skipped() {
    let outcome = |url: &str, skipped| Outcome {
        name: "r".into(),
        method: "GET",
        url: url.into(),
        status: 200,
        duration_ms: 12,
        size: 34,
        error: None,
        tests: Vec::new(),
        unresolved: Vec::new(),
        iteration: None,
        skipped,
        attempts: 1,
        passed: true,
    };
    let outcomes = [
        outcome("https://a.test/?token=run-secret", false),
        outcome("https://a.test/skipped", true),
    ];
    let entries: Vec<Entry<'_>> = outcomes
        .iter()
        .map(|outcome| Entry {
            suite: "s",
            outcome,
        })
        .collect();
    let text = run(&entries, 0);
    assert!(!text.contains("run-secret") && !text.contains("skipped"));
    let file: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(file["log"]["entries"][0]["response"]["content"]["size"], 34);
}

#[test]
fn a_file_without_calls_says_why() {
    let error = |text: &str| import(text, HarOptions::default()).unwrap_err();
    assert_eq!(error(r#"{"log":{}}"#), "it has no list of entries");
    assert_eq!(error(r#"{"log":{"entries":[]}}"#), "it holds no calls");
    assert_eq!(
        error(r#"{"log":{"entries":[{}, 3]}}"#),
        "no call is left to import: 2 entries left out Rustman can't send (another method, or not http)"
    );
    assert_eq!(
        import_collection(r#"{"log":{"version":"1.2","creator":{},"entries":[]}}"#).unwrap_err(),
        "This looks like a HAR file, but it holds no calls"
    );
}
