use std::fmt::Write as _;

use rustman_core::batch::{Outcome, Report};

pub struct Entry<'a> {
    pub suite: &'a str,
    pub outcome: &'a Outcome,
}

const SECRET_PARAMETERS: [&str; 12] = [
    "token",
    "access_token",
    "refresh_token",
    "id_token",
    "key",
    "api_key",
    "apikey",
    "secret",
    "client_secret",
    "password",
    "signature",
    "auth",
];

/// `url` without the password before its host and the values of parameters
/// named like a secret.
pub fn masked_url(url: &str) -> String {
    let url = without_password(url);
    let Some((base, rest)) = url.split_once('?') else {
        return url;
    };
    let (query, fragment) = match rest.split_once('#') {
        Some((query, fragment)) => (query, Some(fragment)),
        None => (rest, None),
    };
    let mut out = format!("{base}?{}", masked_query(query));
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

fn without_password(url: &str) -> String {
    let parts = url.split_once("://").and_then(|(scheme, rest)| {
        let authority = rest.split(['/', '?', '#']).next()?;
        let (user, _) = authority.rsplit_once('@')?;
        let (name, _) = user.split_once(':')?;
        Some((scheme, name, &rest[user.len()..]))
    });
    match parts {
        Some((scheme, name, rest)) => format!("{scheme}://{name}:***{rest}"),
        None => url.to_owned(),
    }
}

pub(crate) fn masked_query(query: &str) -> String {
    query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((name, _)) if is_secret_parameter(name) => format!("{name}=***"),
            _ => pair.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

fn is_secret_parameter(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_PARAMETERS.contains(&name.as_str())
}

pub fn json(entries: &[Entry<'_>]) -> String {
    let outcomes: Vec<Outcome> = entries
        .iter()
        .map(|entry| {
            let mut outcome = entry.outcome.clone();
            outcome.url = masked_url(&outcome.url);
            outcome
        })
        .collect();
    let mut text = serde_json::to_string_pretty(&Report::of(&outcomes)).unwrap_or_default();
    text.push('\n');
    text
}

fn display_name(outcome: &Outcome) -> String {
    let label = format!("{} {}", outcome.method, outcome.name);
    match outcome.iteration {
        Some(pass) => format!("#{pass} {label}"),
        None => label,
    }
}

fn why_failed(outcome: &Outcome) -> Vec<String> {
    let mut reasons: Vec<String> = outcome
        .tests
        .iter()
        .filter(|test| !test.passed)
        .map(|test| test.name.clone())
        .collect();
    if outcome.status >= 400 {
        reasons.insert(0, format!("status {}", outcome.status));
    }
    if !outcome.unresolved.is_empty() {
        let names: Vec<String> = outcome
            .unresolved
            .iter()
            .map(|name| format!("{{{{{name}}}}}"))
            .collect();
        reasons.push(format!("not defined: {}", names.join(", ")));
    }
    if reasons.is_empty() {
        reasons.push("the request failed".to_owned());
    }
    reasons
}

fn seconds(millis: u64) -> String {
    format!("{}.{:03}", millis / 1000, millis % 1000)
}

fn suites<'a>(entries: &'a [Entry<'a>]) -> Vec<(&'a str, Vec<&'a Outcome>)> {
    let mut suites: Vec<(&str, Vec<&Outcome>)> = Vec::new();
    for entry in entries {
        match suites.iter_mut().find(|(name, _)| *name == entry.suite) {
            Some((_, outcomes)) => outcomes.push(entry.outcome),
            None => suites.push((entry.suite, vec![entry.outcome])),
        }
    }
    suites
}

fn is_error(outcome: &Outcome) -> bool {
    !outcome.skipped && outcome.error.is_some()
}

pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn junit(entries: &[Entry<'_>]) -> String {
    let grouped = suites(entries);
    let count = |select: fn(&Outcome) -> bool| -> usize {
        entries.iter().filter(|entry| select(entry.outcome)).count()
    };
    let failures = count(|o| !o.passed && !is_error(o));
    let errors = count(is_error);
    let total_time: u64 = entries.iter().map(|e| e.outcome.duration_ms).sum();
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        xml,
        "<testsuites name=\"Rustman\" tests=\"{}\" failures=\"{failures}\" errors=\"{errors}\" time=\"{}\">",
        entries.len(),
        seconds(total_time)
    );
    for (name, outcomes) in grouped {
        let suite_failures = outcomes
            .iter()
            .filter(|o| !o.passed && !is_error(o))
            .count();
        let suite_errors = outcomes.iter().filter(|o| is_error(o)).count();
        let skipped = outcomes.iter().filter(|o| o.skipped).count();
        let time: u64 = outcomes.iter().map(|o| o.duration_ms).sum();
        let _ = writeln!(
            xml,
            "  <testsuite name=\"{}\" tests=\"{}\" failures=\"{suite_failures}\" errors=\"{suite_errors}\" skipped=\"{skipped}\" time=\"{}\">",
            xml_escape(name),
            outcomes.len(),
            seconds(time)
        );
        for outcome in outcomes {
            junit_case(&mut xml, name, outcome);
        }
        xml.push_str("  </testsuite>\n");
    }
    xml.push_str("</testsuites>\n");
    xml
}

fn junit_case(xml: &mut String, suite: &str, outcome: &Outcome) {
    let _ = write!(
        xml,
        "    <testcase classname=\"{}\" name=\"{}\" time=\"{}\"",
        xml_escape(suite),
        xml_escape(&display_name(outcome)),
        seconds(outcome.duration_ms)
    );
    let url = masked_url(&outcome.url);
    let status = if outcome.status == 0 {
        "no response".to_owned()
    } else {
        outcome.status.to_string()
    };
    let output = format!("{} {url} -> {status}", outcome.method);
    if outcome.skipped {
        xml.push_str(">\n      <skipped/>\n");
    } else if let Some(error) = outcome.error.as_deref().filter(|_| is_error(outcome)) {
        let _ = write!(
            xml,
            ">\n      <error message=\"{}\" type=\"RequestError\">{}</error>\n",
            xml_escape(error),
            xml_escape(error)
        );
    } else if !outcome.passed {
        let reasons = why_failed(outcome);
        let _ = write!(
            xml,
            ">\n      <failure message=\"{}\" type=\"AssertionFailure\">{}</failure>\n",
            xml_escape(&reasons[0]),
            xml_escape(&reasons.join("\n"))
        );
    } else {
        xml.push_str(">\n");
    }
    let _ = writeln!(
        xml,
        "      <system-out>{}</system-out>",
        xml_escape(&output)
    );
    xml.push_str("    </testcase>\n");
}

pub fn html_escape(text: &str) -> String {
    xml_escape(text)
}

const STYLE: &str = "body{font:14px/1.5 system-ui,sans-serif;margin:2rem auto;max-width:60rem;padding:0 1rem;color:#1b1f24;background:#fff}\
h1{font-size:1.4rem;margin:0 0 .25rem}h2{font-size:1.1rem;margin:2rem 0 .5rem}\
.summary{margin:0 0 1rem;color:#4b5563}\
table{border-collapse:collapse;width:100%}th,td{text-align:left;padding:.35rem .6rem;border-bottom:1px solid #e5e7eb;vertical-align:top}\
th{font-weight:600;color:#374151}\
.pass{color:#166534}.fail{color:#b91c1c}.skip{color:#6b7280}\
.mono{font-family:ui-monospace,Consolas,monospace;font-size:.9em;word-break:break-all}\
ul{margin:.2rem 0 0;padding-left:1.2rem}";

pub fn html(title: &str, entries: &[Entry<'_>]) -> String {
    let failed = entries.iter().filter(|e| !e.outcome.passed).count();
    let mut page =
        String::from("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    let _ = writeln!(
        page,
        "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>{}</title>\n<style>{STYLE}</style>\n</head>\n<body>",
        html_escape(title)
    );
    let _ = writeln!(page, "<h1>{}</h1>", html_escape(title));
    let _ = writeln!(
        page,
        "<p class=\"summary\">{} request{}, {failed} failed</p>",
        entries.len(),
        if entries.len() == 1 { "" } else { "s" }
    );
    for (name, outcomes) in suites(entries) {
        let _ = writeln!(
            page,
            "<h2>{}</h2>\n<table>\n<thead><tr><th>Result</th><th>Request</th><th>Status</th><th>Time</th><th>Details</th></tr></thead>\n<tbody>",
            html_escape(name)
        );
        for outcome in outcomes {
            html_row(&mut page, outcome);
        }
        page.push_str("</tbody>\n</table>\n");
    }
    page.push_str("</body>\n</html>\n");
    page
}

fn html_row(page: &mut String, outcome: &Outcome) {
    let (class, label) = if outcome.skipped {
        ("skip", "Skipped")
    } else if outcome.passed {
        ("pass", "Passed")
    } else {
        ("fail", "Failed")
    };
    let status = if outcome.skipped {
        "-".to_owned()
    } else if outcome.status == 0 {
        "none".to_owned()
    } else {
        outcome.status.to_string()
    };
    let mut details = String::new();
    if let Some(error) = &outcome.error {
        let _ = write!(details, "<div class=\"fail\">{}</div>", html_escape(error));
    }
    if !outcome.passed && outcome.error.is_none() {
        details.push_str("<ul>");
        for reason in why_failed(outcome) {
            let _ = write!(details, "<li class=\"fail\">{}</li>", html_escape(&reason));
        }
        details.push_str("</ul>");
    }
    let passed_tests = outcome.tests.iter().filter(|t| t.passed).count();
    if !outcome.tests.is_empty() {
        let _ = write!(
            details,
            "<div class=\"skip\">{passed_tests} of {} tests passed</div>",
            outcome.tests.len()
        );
    }
    let _ = writeln!(
        page,
        "<tr><td class=\"{class}\">{label}</td><td>{}<div class=\"mono skip\">{}</div></td><td>{status}</td><td>{} ms</td><td>{details}</td></tr>",
        html_escape(&display_name(outcome)),
        html_escape(&masked_url(&outcome.url)),
        outcome.duration_ms
    );
}

#[cfg(test)]
mod tests {
    use rustman_core::batch::TestOutcome;

    use super::*;

    fn outcome(name: &str, status: u16, passed: bool) -> Outcome {
        Outcome {
            name: name.to_owned(),
            method: "GET",
            url: "https://api.test/items?token=abc&page=2".to_owned(),
            status,
            duration_ms: 1234,
            size: 10,
            error: None,
            tests: Vec::new(),
            unresolved: Vec::new(),
            iteration: None,
            skipped: false,
            attempts: 1,
            passed,
        }
    }

    fn entries<'a>(items: &'a [(&'a str, Outcome)]) -> Vec<Entry<'a>> {
        items
            .iter()
            .map(|(suite, outcome)| Entry { suite, outcome })
            .collect()
    }

    #[test]
    fn secret_query_values_are_masked_and_the_rest_kept() {
        assert_eq!(
            masked_url("https://a.test/x?Token=abc&page=2&api_key=k#top"),
            "https://a.test/x?Token=***&page=2&api_key=***#top"
        );
        assert_eq!(masked_url("https://a.test/x"), "https://a.test/x");
        assert_eq!(
            masked_url("https://ada:pw@a.test/x@y?key=1"),
            "https://ada:***@a.test/x@y?key=***"
        );
        assert_eq!(
            masked_url("https://a.test/?q=a:b@c"),
            "https://a.test/?q=a:b@c"
        );
    }

    #[test]
    fn junit_counts_failures_errors_and_skips_per_suite() {
        let mut broken = outcome("Broken", 500, false);
        broken.tests.push(TestOutcome {
            name: "body has id".to_owned(),
            passed: false,
        });
        let mut down = outcome("Down", 0, false);
        down.error = Some("connection refused".to_owned());
        let mut skipped = outcome("Skipped", 0, true);
        skipped.skipped = true;
        let items = [
            ("Shop", outcome("Fine", 200, true)),
            ("Shop", broken),
            ("Shop", down),
            ("Admin", skipped),
        ];

        let xml = junit(&entries(&items));

        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites name=\"Rustman\" tests=\"4\" failures=\"1\" errors=\"1\" time=\"4.936\">"), "{xml}");
        assert!(xml.contains("<testsuite name=\"Shop\" tests=\"3\" failures=\"1\" errors=\"1\" skipped=\"0\" time=\"3.702\">"));
        assert!(xml.contains("<testsuite name=\"Admin\" tests=\"1\" failures=\"0\" errors=\"0\" skipped=\"1\" time=\"1.234\">"));
        assert!(xml.contains("<failure message=\"status 500\" type=\"AssertionFailure\">status 500\nbody has id</failure>"));
        assert!(xml.contains(
            "<error message=\"connection refused\" type=\"RequestError\">connection refused</error>"
        ));
        assert!(xml.contains("<skipped/>"));
        assert!(xml.contains(
            "<system-out>GET https://api.test/items?token=***&amp;page=2 -&gt; 200</system-out>"
        ));
        assert!(!xml.contains("abc"));
    }

    #[test]
    fn xml_drops_characters_it_cannot_hold_and_escapes_the_rest() {
        assert_eq!(
            xml_escape("a<b>&\"'\u{1}\u{b}c\n"),
            "a&lt;b&gt;&amp;&quot;&apos;c\n"
        );
    }

    #[test]
    fn html_escapes_every_value_and_holds_no_script_or_outside_host() {
        let mut hostile = outcome("<script>alert(1)</script>", 200, false);
        hostile.url = "https://a.test/<img src=x onerror=1>".to_owned();
        hostile.tests.push(TestOutcome {
            name: "<b>bad</b>".to_owned(),
            passed: false,
        });
        let items = [("<svg onload=1>", hostile)];

        let page = html("Run <1>", &entries(&items));

        assert!(!page.contains("<script"), "{page}");
        assert!(!page.contains("<img"));
        assert!(!page.contains("<svg"));
        assert!(!page.contains("<b>bad"));
        assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(page.contains("<title>Run &lt;1&gt;</title>"));
        assert!(!page.contains("http://") && !page.contains("<link"));
        assert!(page.contains("1 request, 1 failed"));
    }

    #[test]
    fn json_report_masks_secret_query_values() {
        let items = [("Shop", outcome("Fine", 200, true))];

        let text = json(&entries(&items));

        assert!(text.contains("token=***"));
        assert!(!text.contains("abc"));
        assert!(text.ends_with("}\n"));
    }

    #[test]
    fn a_data_pass_is_numbered_in_the_name() {
        let mut second = outcome("Fine", 200, true);
        second.iteration = Some(2);
        let items = [("Shop", second)];

        assert!(junit(&entries(&items)).contains("name=\"#2 GET Fine\""));
    }
}

fn micros_text(micros: u64) -> String {
    if micros < 1_000 {
        format!("{micros} µs")
    } else if micros < 1_000_000 {
        format!("{:.1} ms", micros as f64 / 1_000.0)
    } else {
        format!("{:.2} s", micros as f64 / 1_000_000.0)
    }
}

fn sparkline(values: &[f64]) -> String {
    const WIDTH: f64 = 560.0;
    const HEIGHT: f64 = 70.0;
    if values.len() < 2 {
        return String::new();
    }
    let top = values.iter().copied().fold(f64::MIN_POSITIVE, f64::max);
    let step = WIDTH / (values.len() - 1) as f64;
    let points: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{:.1},{:.1}", i as f64 * step, HEIGHT - v / top * HEIGHT))
        .collect();
    format!(
        "<svg viewBox=\"0 0 {WIDTH} {HEIGHT}\" width=\"{WIDTH}\" height=\"{HEIGHT}\" role=\"img\"><polyline fill=\"none\" stroke=\"#2563eb\" stroke-width=\"2\" points=\"{}\"/></svg>",
        points.join(" ")
    )
}

pub fn load_html(title: &str, summary: &rustman_core::load::LoadSummary) -> String {
    let mut page =
        String::from("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    let _ = writeln!(
        page,
        "<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n<title>{}</title>\n<style>{STYLE}</style>\n</head>\n<body>",
        html_escape(title)
    );
    let _ = writeln!(page, "<h1>{}</h1>", html_escape(title));
    let verdict = if summary.passed() {
        "all thresholds passed"
    } else {
        "a threshold failed"
    };
    let _ = writeln!(
        page,
        "<p class=\"summary\">{} requests in {:.1} s, {:.1} per second, {} failed ({:.2} %), {verdict}{}</p>",
        summary.requests,
        summary.duration_ms as f64 / 1000.0,
        summary.rps,
        summary.errors,
        summary.error_rate * 100.0,
        if summary.stopped_early {
            ", stopped early"
        } else {
            ""
        }
    );
    let latency = &summary.latency;
    let _ = writeln!(
        page,
        "<h2>Latency</h2>\n<table>\n<thead><tr><th>Min</th><th>Mean</th><th>p50</th><th>p90</th><th>p95</th><th>p99</th><th>Max</th></tr></thead>\n<tbody><tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr></tbody>\n</table>",
        micros_text(latency.min_us),
        micros_text(latency.mean_us),
        micros_text(latency.p50_us),
        micros_text(latency.p90_us),
        micros_text(latency.p95_us),
        micros_text(latency.p99_us),
        micros_text(latency.max_us)
    );
    if !summary.thresholds.is_empty() {
        page.push_str("<h2>Thresholds</h2>\n<table>\n<thead><tr><th>Result</th><th>Threshold</th><th>Measured</th></tr></thead>\n<tbody>\n");
        for threshold in &summary.thresholds {
            let (class, label) = if threshold.passed {
                ("pass", "Passed")
            } else {
                ("fail", "Failed")
            };
            let _ = writeln!(
                page,
                "<tr><td class=\"{class}\">{label}</td><td class=\"mono\">{}</td><td>{:.2}</td></tr>",
                html_escape(&threshold.text),
                threshold.actual
            );
        }
        page.push_str("</tbody>\n</table>\n");
    }
    if !summary.per_request.is_empty() {
        page.push_str("<h2>Requests</h2>\n<table>\n<thead><tr><th>Request</th><th>Count</th><th>Failed</th><th>p50</th><th>p95</th><th>p99</th></tr></thead>\n<tbody>\n");
        for request in &summary.per_request {
            let _ = writeln!(
                page,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(&request.name),
                request.requests,
                request.errors,
                micros_text(request.latency.p50_us),
                micros_text(request.latency.p95_us),
                micros_text(request.latency.p99_us)
            );
        }
        page.push_str("</tbody>\n</table>\n");
    }
    if summary.series.len() > 1 {
        let rps: Vec<f64> = summary.series.iter().map(|s| s.requests as f64).collect();
        let p95: Vec<f64> = summary.series.iter().map(|s| s.p95_us as f64).collect();
        let _ = writeln!(
            page,
            "<h2>Requests per second</h2>\n{}\n<h2>p95 latency</h2>\n{}",
            sparkline(&rps),
            sparkline(&p95)
        );
    }
    page.push_str("</body>\n</html>\n");
    page
}

pub fn load_junit(title: &str, summary: &rustman_core::load::LoadSummary) -> String {
    let failures = summary.thresholds.iter().filter(|t| !t.passed).count();
    let time = seconds(summary.duration_ms);
    let name = xml_escape(title);
    let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        xml,
        "<testsuites name=\"Rustman load\" tests=\"{}\" failures=\"{failures}\" errors=\"0\" time=\"{time}\">",
        summary.thresholds.len()
    );
    let _ = writeln!(
        xml,
        "  <testsuite name=\"{name}\" tests=\"{}\" failures=\"{failures}\" errors=\"0\" skipped=\"0\" time=\"{time}\">",
        summary.thresholds.len()
    );
    for threshold in &summary.thresholds {
        let case = xml_escape(&threshold.text);
        if threshold.passed {
            let _ = writeln!(
                xml,
                "    <testcase classname=\"{name}\" name=\"{case}\" time=\"0\"/>"
            );
        } else {
            let message = xml_escape(&format!(
                "{} (measured {:.2})",
                threshold.text, threshold.actual
            ));
            let _ = writeln!(
                xml,
                "    <testcase classname=\"{name}\" name=\"{case}\" time=\"0\">\n      <failure message=\"{message}\"/>\n    </testcase>"
            );
        }
    }
    xml.push_str("  </testsuite>\n</testsuites>\n");
    xml
}
