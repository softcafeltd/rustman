use rustman_core::batch::{Outcome, TestOutcome};
use rustman_formats::report::{Entry, html, junit};

fn outcome(name: &str, status: u16, passed: bool) -> Outcome {
    Outcome {
        name: name.to_owned(),
        method: "GET",
        url: format!("https://api.test/{}?token=abc&page=2", name.to_lowercase()),
        status,
        duration_ms: 250,
        size: 12,
        error: None,
        tests: Vec::new(),
        unresolved: Vec::new(),
        iteration: None,
        skipped: false,
        attempts: 1,
        passed,
    }
}

fn sample() -> Vec<(String, Outcome)> {
    let mut broken = outcome("Broken", 500, false);
    broken.tests.push(TestOutcome {
        name: "status is 200".to_owned(),
        passed: false,
    });
    let mut down = outcome("Down", 0, false);
    down.error = Some("connection refused".to_owned());
    let mut skipped = outcome("Skipped", 0, true);
    skipped.skipped = true;
    vec![
        ("Shop".to_owned(), outcome("Fine", 200, true)),
        ("Shop".to_owned(), broken),
        ("Shop".to_owned(), down),
        ("Admin".to_owned(), skipped),
    ]
}

fn entries(items: &[(String, Outcome)]) -> Vec<Entry<'_>> {
    items
        .iter()
        .map(|(suite, outcome)| Entry { suite, outcome })
        .collect()
}

fn tag_names(xml: &str) -> Vec<(bool, String)> {
    let mut tags = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find('<') {
        let end = rest[start..].find('>').expect("every tag closes") + start;
        let tag = &rest[start + 1..end];
        rest = &rest[end + 1..];
        if tag.starts_with('?') || tag.ends_with('/') {
            continue;
        }
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .split_whitespace()
            .next()
            .expect("a tag has a name")
            .to_owned();
        tags.push((closing, name));
    }
    tags
}

#[test]
fn the_junit_report_matches_its_fixture() {
    let items = sample();

    let xml = junit(&entries(&items));

    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/junit.xml");
    if std::env::var_os("RUSTMAN_BLESS").is_some_and(|v| v == "1") {
        std::fs::write(&fixture, &xml).unwrap();
    }
    let expected = std::fs::read_to_string(&fixture)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(xml, expected);
}

#[test]
fn the_junit_report_is_well_formed_and_uses_only_the_standard_elements() {
    let items = sample();

    let xml = junit(&entries(&items));

    let mut open: Vec<String> = Vec::new();
    for (closing, name) in tag_names(&xml) {
        assert!(
            [
                "testsuites",
                "testsuite",
                "testcase",
                "failure",
                "error",
                "skipped",
                "system-out"
            ]
            .contains(&name.as_str()),
            "unexpected element {name}"
        );
        if closing {
            assert_eq!(open.pop().as_deref(), Some(name.as_str()), "{xml}");
        } else {
            open.push(name);
        }
    }
    assert!(open.is_empty());
    assert!(xml.contains("<testsuite name=\"Shop\" tests=\"3\""));
    assert!(xml.contains("<testsuite name=\"Admin\" tests=\"1\""));
}

#[test]
fn a_script_tag_in_a_request_name_cannot_reach_either_format() {
    let mut hostile = outcome("<script>alert(1)</script>", 200, true);
    hostile.method = "GET";
    let items = vec![("<script>x</script>".to_owned(), hostile)];

    let page = html("<script>", &entries(&items));
    let xml = junit(&entries(&items));

    assert!(!page.contains("<script"));
    assert!(!xml.contains("<script"));
    assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
}

#[test]
fn a_load_report_is_one_offline_page_that_escapes_names() {
    use rustman_core::load::{
        LatencyStats, LoadSummary, RequestSummary, SecondStats, ThresholdResult,
    };
    let summary = LoadSummary {
        requests: 120,
        errors: 3,
        error_rate: 0.025,
        rps: 40.0,
        duration_ms: 3_000,
        latency: LatencyStats {
            p95_us: 1_500_000,
            ..LatencyStats::default()
        },
        per_request: vec![RequestSummary {
            name: "<script>alert(1)</script>".to_owned(),
            requests: 120,
            errors: 3,
            latency: LatencyStats::default(),
        }],
        series: (1..=3)
            .map(|second| SecondStats {
                second,
                requests: 40 + second,
                ..SecondStats::default()
            })
            .collect(),
        thresholds: vec![ThresholdResult {
            text: "p95<500ms".to_owned(),
            actual: 1500.0,
            passed: false,
        }],
        ..LoadSummary::default()
    };
    let page = rustman_formats::report::load_html("Load <test>", &summary);
    assert!(page.contains("a threshold failed"));
    assert!(page.contains("1.50 s"));
    assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(page.contains("Load &lt;test&gt;"));
    assert!(!page.contains("<script"), "no script in the page");
    assert!(!page.contains("<link") && !page.contains("http://") && !page.contains("https://"));
    assert!(page.contains("<polyline"));
}
