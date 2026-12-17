use std::collections::HashMap;

use rustman_core::compare::response_text;
use rustman_core::domain::environment::AppEnvironment;
use rustman_core::domain::response::HttpResponse;
use rustman_core::matrix::{Cell, build};

fn environment(id: &str, values: &[(&str, &str)], secret: &[&str]) -> AppEnvironment {
    AppEnvironment {
        id: id.into(),
        name: id.to_uppercase(),
        variables: values
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        secret: secret.iter().map(|s| (*s).to_owned()).collect(),
        ..AppEnvironment::default()
    }
}

#[test]
fn the_matrix_lists_every_name_once_and_marks_gaps() {
    let dev = environment("dev", &[("host", "localhost"), ("key", "k1")], &["key"]);
    let prod = environment("prod", &[("host", "api.example.com")], &[]);
    let matrix = build(&[dev, prod]);
    let names: Vec<&str> = matrix.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["host", "key"]);
    assert!(!matrix.rows[0].has_missing());
    assert!(matrix.rows[1].has_missing());
    assert_eq!(matrix.rows[1].cells[1], Cell::Missing);
    assert!(matches!(
        &matrix.rows[1].cells[0],
        Cell::Value { secret: true, .. }
    ));
    assert_eq!(matrix.environments[1], ("prod".into(), "PROD".into()));
}

#[test]
fn a_disabled_variable_shows_as_disabled_not_missing() {
    let mut dev = environment("dev", &[("host", "localhost")], &[]);
    dev.set_enabled("host", false);
    let matrix = build(&[dev]);
    assert!(matches!(
        &matrix.rows[0].cells[0],
        Cell::Value { enabled: false, .. }
    ));
}

#[test]
fn put_creates_or_updates_only_that_environment() {
    let mut dev = environment("dev", &[("host", "a")], &[]);
    let prod = environment("prod", &[], &[]);
    dev.put("host", "b".into());
    dev.put("port", "80".into());
    assert_eq!(dev.value_of("host").map(String::as_str), Some("b"));
    assert_eq!(dev.value_of("port").map(String::as_str), Some("80"));
    assert!(prod.value_of("host").is_none());
}

fn response(status: u16, headers: &[(&str, &str)], body: &str) -> HttpResponse {
    HttpResponse {
        status,
        status_text: "OK".into(),
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect::<HashMap<_, _>>(),
        body: body.into(),
        ..HttpResponse::default()
    }
}

#[test]
fn response_text_sorts_headers_and_drops_volatile_ones() {
    let text = response_text(&response(
        200,
        &[
            ("X-B", "2"),
            ("Date", "now"),
            ("Authorization", "secret"),
            ("X-A", "1"),
        ],
        "{\"id\":1}",
    ));
    assert_eq!(text, "HTTP 200 OK\nx-a: 1\nx-b: 2\n\n{\"id\":1}\n");
}

#[test]
fn response_text_differs_by_status_header_and_body() {
    let a = response_text(&response(200, &[("X-Env", "dev")], "one"));
    let b = response_text(&response(404, &[("X-Env", "prod")], "two"));
    assert_ne!(a, b);
    assert!(a.contains("x-env: dev") && b.contains("x-env: prod"));
}

#[test]
fn a_failed_request_reads_as_no_response() {
    let failed = HttpResponse {
        error: Some("connection refused".into()),
        ..HttpResponse::default()
    };
    assert_eq!(response_text(&failed), "No response: connection refused\n");
}
