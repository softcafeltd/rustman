use std::io::{self, Write};
use std::path::PathBuf;

use rustman_core::batch::Report;
pub(crate) use rustman_core::batch::{Outcome, failures};
use rustman_core::text::human_size;
use rustman_formats::report::{self, Entry};

use crate::args::Reporter;

/// `STATUS  TIME  SIZE  METHOD NAME`, the error after it if any, then a line
/// per failed test.
pub(crate) fn line(out: &mut impl Write, outcome: &Outcome) -> io::Result<()> {
    let (status, time, size) = if outcome.skipped {
        ("SKIP".to_owned(), "-".to_owned(), "-".to_owned())
    } else if outcome.status == 0 {
        ("ERR".to_owned(), "-".to_owned(), "-".to_owned())
    } else {
        (
            outcome.status.to_string(),
            format!("{} ms", outcome.duration_ms),
            human_size(outcome.size),
        )
    };
    write!(
        out,
        "{status:<6} {time:>8}  {size:>9}  {} {}",
        outcome.method, outcome.name
    )?;
    match &outcome.error {
        Some(error) => writeln!(out, "  {error}")?,
        None => writeln!(out)?,
    }
    for test in outcome.tests.iter().filter(|t| !t.passed) {
        writeln!(out, "{:>29}failed: {}", "", test.name)?;
    }
    if !outcome.unresolved.is_empty() {
        let names: Vec<String> = outcome
            .unresolved
            .iter()
            .map(|n| format!("{{{{{n}}}}}"))
            .collect();
        writeln!(out, "{:>29}not defined: {}", "", names.join(", "))?;
    }
    Ok(())
}

pub(crate) fn summary(out: &mut impl Write, outcomes: &[Outcome]) -> io::Result<()> {
    let failed = failures(outcomes);
    let noun = if outcomes.len() == 1 {
        "request"
    } else {
        "requests"
    };
    writeln!(out, "\n{} {noun}, {failed} failed", outcomes.len())
}

pub(crate) fn json(out: &mut impl Write, outcomes: &[Outcome]) -> io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, &Report::of(outcomes))?;
    writeln!(out)
}

pub(crate) fn write_files(
    reporters: &[(Reporter, PathBuf)],
    suites: &[String],
    outcomes: &[Outcome],
) -> Result<(), String> {
    let entries: Vec<Entry<'_>> = suites
        .iter()
        .zip(outcomes)
        .map(|(suite, outcome)| Entry { suite, outcome })
        .collect();
    for (reporter, path) in reporters {
        let text = match reporter {
            Reporter::Json => report::json(&entries),
            Reporter::Junit => report::junit(&entries),
            Reporter::Html => report::html("Rustman run", &entries),
            Reporter::Table => table(outcomes).map_err(|e| e.to_string())?,
        };
        std::fs::write(path, text).map_err(|e| {
            format!(
                "cannot write the {} report to {}: {e}",
                reporter_name(*reporter),
                path.display()
            )
        })?;
    }
    Ok(())
}

fn reporter_name(reporter: Reporter) -> &'static str {
    match reporter {
        Reporter::Table => "table",
        Reporter::Json => "json",
        Reporter::Junit => "junit",
        Reporter::Html => "html",
    }
}

fn table(outcomes: &[Outcome]) -> io::Result<String> {
    let mut buffer = Vec::new();
    for outcome in outcomes {
        line(&mut buffer, outcome)?;
    }
    summary(&mut buffer, outcomes)?;
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

#[cfg(test)]
mod tests {
    use rustman_core::domain::collection::SavedRequest;
    use rustman_core::domain::response::HttpResponse;
    use rustman_core::run::Run;
    use rustman_core::script::{ScriptsOutcome, TestResult};

    use super::*;

    fn outcome(status: u16, error: Option<&str>, tests: &[(&str, bool)]) -> Outcome {
        let request = SavedRequest::new_in("c".into(), "List items".into()).into();
        let run = Run {
            request,
            pre_request: ScriptsOutcome::default(),
            response: Some(HttpResponse {
                status,
                duration_ms: 12,
                body_size: 1536,
                error: error.map(Into::into),
                ..HttpResponse::default()
            }),
            tests: ScriptsOutcome {
                tests: tests
                    .iter()
                    .map(|(name, passed)| TestResult {
                        name: (*name).to_owned(),
                        passed: *passed,
                    })
                    .collect(),
                ..ScriptsOutcome::default()
            },
        };
        Outcome::new("List items", "https://x.io/items".into(), &run)
    }

    fn printed(write: impl Fn(&mut Vec<u8>) -> io::Result<()>) -> String {
        let mut out = Vec::new();
        write(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_line_shows_status_time_size_name_and_failed_tests() {
        assert_eq!(
            printed(|out| line(out, &outcome(200, None, &[]))),
            "200       12 ms     1.5 KB  GET List items\n"
        );
        assert_eq!(
            printed(|out| line(out, &outcome(0, Some("Connection failed: refused"), &[]))),
            "ERR           -          -  GET List items  Connection failed: refused\n"
        );
        assert_eq!(
            printed(|out| line(out, &outcome(200, None, &[("ok", true), ("has id", false)]))),
            "200       12 ms     1.5 KB  GET List items\n                             failed: has id\n"
        );
    }

    #[test]
    fn failures_are_errors_statuses_from_400_and_failed_tests() {
        let outcomes = [
            outcome(200, None, &[("ok", true)]),
            outcome(399, None, &[]),
            outcome(400, None, &[]),
            outcome(0, Some("x"), &[]),
            outcome(200, None, &[("no", false)]),
        ];
        assert_eq!(failures(&outcomes), 3);
        assert_eq!(
            printed(|out| summary(out, &outcomes)),
            "\n5 requests, 3 failed\n"
        );
    }
}
