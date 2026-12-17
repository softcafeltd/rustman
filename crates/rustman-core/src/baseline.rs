use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::diff::{Diff, diff_lines, normalise_json};
use crate::domain::response::HttpResponse;
use crate::json_path::JsonPath;
use crate::secrets::CREDENTIAL_HEADERS;

pub const IGNORED: &str = "<ignored>";

const VOLATILE_HEADERS: [&str; 8] = [
    "date",
    "age",
    "content-length",
    "set-cookie",
    "expires",
    "last-modified",
    "x-request-id",
    "request-id",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaselineRules {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore_headers: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compare_headers: bool,
}

impl BaselineRules {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn invalid_paths(&self) -> Vec<(&str, String)> {
        self.ignore_paths
            .iter()
            .filter_map(|path| {
                JsonPath::parse(path)
                    .err()
                    .map(|e| (path.as_str(), e.to_string()))
            })
            .collect()
    }

    pub fn ignores_header(&self, name: &str) -> bool {
        VOLATILE_HEADERS
            .iter()
            .chain(CREDENTIAL_HEADERS.iter())
            .any(|kept_out| kept_out.eq_ignore_ascii_case(name))
            || self
                .ignore_headers
                .iter()
                .any(|ignored| ignored.trim().eq_ignore_ascii_case(name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub request_id: String,
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBaseline {
    pub env_id: String,
    pub recorded_at: i64,
    pub snapshot: Snapshot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderDiff {
    pub name: String,
    pub expected: Option<String>,
    pub actual: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BaselineResult {
    pub status_changed: Option<(u16, u16)>,
    pub content_type_changed: Option<(String, String)>,
    pub header_diffs: Vec<HeaderDiff>,
    pub body_diff: Option<Diff>,
    pub body_too_large: bool,
}

impl BaselineResult {
    pub fn is_match(&self) -> bool {
        self.status_changed.is_none()
            && self.content_type_changed.is_none()
            && self.header_diffs.is_empty()
            && self.body_diff.is_none()
            && !self.body_too_large
    }

    pub fn summary(&self) -> String {
        if self.is_match() {
            return "baseline: matches the recorded response".to_owned();
        }
        let mut reasons = Vec::new();
        if let Some((was, now)) = self.status_changed {
            reasons.push(format!("status {was} became {now}"));
        }
        if let Some((was, now)) = &self.content_type_changed {
            reasons.push(format!("content type {was:?} became {now:?}"));
        }
        if !self.header_diffs.is_empty() {
            let names: Vec<&str> = self.header_diffs.iter().map(|d| d.name.as_str()).collect();
            reasons.push(format!("headers changed: {}", names.join(", ")));
        }
        if let Some(diff) = &self.body_diff {
            reasons.push(format!(
                "body changed (+{} -{} lines)",
                diff.added, diff.removed
            ));
        }
        if self.body_too_large {
            reasons.push("body too large to compare".to_owned());
        }
        format!("baseline: {}", reasons.join("; "))
    }
}

pub fn snapshot(request_id: &str, response: &HttpResponse, rules: &BaselineRules) -> Snapshot {
    let content_type = media_type(header(response, "content-type").unwrap_or_default());
    let mut headers: Vec<(String, String)> = response
        .headers
        .iter()
        .filter(|(name, _)| !rules.ignores_header(name))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    headers.sort();
    Snapshot {
        request_id: request_id.to_owned(),
        status: response.status,
        content_type,
        headers,
        body: normalise_body(&response.body, rules),
    }
}

pub fn compare(
    recorded: &Snapshot,
    response: &HttpResponse,
    rules: &BaselineRules,
) -> BaselineResult {
    let current = snapshot(&recorded.request_id, response, rules);
    let recorded_body = normalise_body(&recorded.body, rules);
    let mut result = BaselineResult::default();
    if recorded.status != current.status {
        result.status_changed = Some((recorded.status, current.status));
    }
    if recorded.content_type != current.content_type {
        result.content_type_changed = Some((recorded.content_type.clone(), current.content_type));
    }
    if rules.compare_headers {
        result.header_diffs = header_diffs(&recorded.headers, &current.headers, rules);
    }
    if recorded_body != current.body {
        match diff_lines(&recorded_body, &current.body) {
            Ok(diff) if !diff.is_identical() => result.body_diff = Some(diff),
            Ok(_) => {}
            Err(_) => result.body_too_large = true,
        }
    }
    result
}

fn header_diffs(
    recorded: &[(String, String)],
    current: &[(String, String)],
    rules: &BaselineRules,
) -> Vec<HeaderDiff> {
    let kept = |(name, _): &&(String, String)| !rules.ignores_header(name);
    let mut names: Vec<&str> = recorded
        .iter()
        .filter(kept)
        .chain(current.iter().filter(kept))
        .map(|(name, _)| name.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    let value_of = |rows: &[(String, String)], name: &str| {
        rows.iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.clone())
    };
    names
        .into_iter()
        .filter_map(|name| {
            let expected = value_of(recorded, name);
            let actual = value_of(current, name);
            (expected != actual).then(|| HeaderDiff {
                name: name.to_owned(),
                expected,
                actual,
            })
        })
        .collect()
}

fn normalise_body(body: &str, rules: &BaselineRules) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(body) else {
        return body.replace("\r\n", "\n");
    };
    let blank = Value::String(IGNORED.to_owned());
    for path in &rules.ignore_paths {
        if let Ok(path) = JsonPath::parse(path) {
            path.replace_all(&mut value, &blank);
        }
    }
    normalise_json(&value.to_string()).unwrap_or_else(|| body.replace("\r\n", "\n"))
}

fn header<'a>(response: &'a HttpResponse, name: &str) -> Option<&'a str> {
    response
        .headers
        .iter()
        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn media_type(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: u16, content_type: &str, body: &str) -> HttpResponse {
        let mut response = HttpResponse {
            status,
            body: body.to_owned(),
            ..HttpResponse::default()
        };
        response
            .headers
            .insert("Content-Type".to_owned(), content_type.to_owned());
        response
    }

    fn rules(paths: &[&str]) -> BaselineRules {
        BaselineRules {
            ignore_paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            ..BaselineRules::default()
        }
    }

    #[test]
    fn an_unchanged_response_matches() {
        let sent = response(200, "application/json", r#"{"b":1,"a":[1,2]}"#);
        let recorded = snapshot("r1", &sent, &BaselineRules::default());

        let again = response(
            200,
            "application/json; charset=utf-8",
            r#"{"a":[1,2],"b":1}"#,
        );

        assert!(compare(&recorded, &again, &BaselineRules::default()).is_match());
    }

    #[test]
    fn a_changed_field_status_or_type_fails_and_says_which() {
        let recorded = snapshot(
            "r1",
            &response(200, "application/json", r#"{"name":"a"}"#),
            &BaselineRules::default(),
        );

        let result = compare(
            &recorded,
            &response(500, "text/plain", r#"{"name":"b"}"#),
            &BaselineRules::default(),
        );

        assert_eq!(result.status_changed, Some((200, 500)));
        assert_eq!(
            result.content_type_changed,
            Some(("application/json".to_owned(), "text/plain".to_owned()))
        );
        let diff = result.body_diff.unwrap();
        assert_eq!((diff.added, diff.removed), (1, 1));
    }

    #[test]
    fn an_ignored_path_may_change() {
        let ignore = rules(&["$.id", "$.items[*].at"]);
        let recorded = snapshot(
            "r1",
            &response(
                200,
                "application/json",
                r#"{"id":1,"keep":true,"items":[{"at":1},{"at":2}]}"#,
            ),
            &ignore,
        );
        assert!(recorded.body.contains(IGNORED));

        let changed = response(
            200,
            "application/json",
            r#"{"id":99,"keep":true,"items":[{"at":7},{"at":8}]}"#,
        );
        assert!(compare(&recorded, &changed, &ignore).is_match());

        let broken = response(
            200,
            "application/json",
            r#"{"id":99,"keep":false,"items":[{"at":7},{"at":8}]}"#,
        );
        assert!(!compare(&recorded, &broken, &ignore).is_match());
    }

    #[test]
    fn a_path_added_after_recording_still_applies_to_both_sides() {
        let recorded = snapshot(
            "r1",
            &response(200, "application/json", r#"{"id":1}"#),
            &BaselineRules::default(),
        );
        let later = response(200, "application/json", r#"{"id":2}"#);

        assert!(!compare(&recorded, &later, &BaselineRules::default()).is_match());
        assert!(compare(&recorded, &later, &rules(&["$.id"])).is_match());
    }

    #[test]
    fn headers_count_only_when_asked_and_never_the_volatile_or_credential_ones() {
        let mut first = response(200, "text/plain", "ok");
        first.headers.insert("X-Version".to_owned(), "1".to_owned());
        first.headers.insert("Date".to_owned(), "monday".to_owned());
        first
            .headers
            .insert("Authorization".to_owned(), "secret".to_owned());
        let mut second = response(200, "text/plain", "ok");
        second
            .headers
            .insert("X-Version".to_owned(), "2".to_owned());
        second
            .headers
            .insert("Date".to_owned(), "tuesday".to_owned());

        let loose = BaselineRules::default();
        let strict = BaselineRules {
            compare_headers: true,
            ..BaselineRules::default()
        };
        let recorded = snapshot("r1", &first, &strict);

        assert!(
            recorded
                .headers
                .iter()
                .all(|(name, _)| name != "authorization" && name != "date")
        );
        assert!(compare(&recorded, &second, &loose).is_match());
        let result = compare(&recorded, &second, &strict);
        assert_eq!(
            result.header_diffs,
            [HeaderDiff {
                name: "x-version".to_owned(),
                expected: Some("1".to_owned()),
                actual: Some("2".to_owned()),
            }]
        );
        let ignoring = BaselineRules {
            ignore_headers: vec!["X-VERSION".to_owned()],
            ..strict
        };
        assert!(compare(&recorded, &second, &ignoring).is_match());
    }

    #[test]
    fn plain_text_bodies_compare_line_by_line_ignoring_line_endings() {
        let recorded = snapshot(
            "r1",
            &response(200, "text/plain", "a\r\nb"),
            &BaselineRules::default(),
        );

        assert!(
            compare(
                &recorded,
                &response(200, "text/plain", "a\nb"),
                &BaselineRules::default()
            )
            .is_match()
        );
        assert!(
            !compare(
                &recorded,
                &response(200, "text/plain", "a\nc"),
                &BaselineRules::default()
            )
            .is_match()
        );
    }

    #[test]
    fn the_summary_names_what_changed() {
        let recorded = snapshot(
            "r1",
            &response(200, "text/plain", "a"),
            &BaselineRules::default(),
        );
        let result = compare(
            &recorded,
            &response(404, "text/plain", "b"),
            &BaselineRules::default(),
        );

        assert_eq!(
            result.summary(),
            "baseline: status 200 became 404; body changed (+1 -1 lines)"
        );
        assert_eq!(
            BaselineResult::default().summary(),
            "baseline: matches the recorded response"
        );
    }

    #[test]
    fn a_bad_ignore_path_is_listed_and_otherwise_skipped() {
        let bad = rules(&["$.ok", "nope["]);

        assert_eq!(bad.invalid_paths().len(), 1);
        assert_eq!(bad.invalid_paths()[0].0, "nope[");
        let recorded = snapshot(
            "r1",
            &response(200, "application/json", r#"{"ok":1}"#),
            &bad,
        );
        assert!(
            compare(
                &recorded,
                &response(200, "application/json", r#"{"ok":2}"#),
                &bad
            )
            .is_match()
        );
    }

    #[test]
    fn default_rules_serialize_to_nothing() {
        assert!(BaselineRules::default().is_default());
        assert_eq!(
            serde_json::to_string(&BaselineRules::default()).unwrap(),
            "{}"
        );
    }
}
