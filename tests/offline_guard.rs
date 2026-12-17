use std::fs;
use std::path::{Path, PathBuf};

const ALLOWED_HOSTS: &[&str] = &[
    "127.0.0.1",
    "localhost",
    "schema.getpostman.com",
    "example.com",
    "api.example.com",
    "staging.example.com",
    "example.invalid",
    "TOKEN",
];

const BANNED_CRATES: &[&str] = &[
    "rustman-update",
    "self-replace",
    "sentry",
    "posthog-rs",
    "mixpanel",
    "segment",
    "opentelemetry",
    "datadog",
    "amplitude",
];

const SCHEMES: &[&str] = &["http://", "https://", "ws://", "wss://", "ftp://"];

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" && name != "fixtures" && name != "target" {
                rust_sources(&path, out);
            }
        } else if name.ends_with(".rs") && !is_test_only_file(&name) {
            out.push(path);
        }
    }
}

fn is_test_only_file(name: &str) -> bool {
    matches!(
        name,
        "tests.rs" | "test_support.rs" | "golden_tests.rs" | "bench.rs"
    )
}

fn production_text(source: &str) -> &str {
    source
        .find("#[cfg(test)]")
        .map_or(source, |end| &source[..end])
}

fn hosts_in(text: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    for scheme in SCHEMES {
        let mut rest = text;
        while let Some(at) = rest.find(scheme) {
            let after = &rest[at + scheme.len()..];
            let host: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
                .collect();
            if !host.is_empty() {
                hosts.push(host);
            }
            rest = after;
        }
    }
    hosts
}

#[test]
fn production_code_names_no_host_outside_the_allowlist() {
    let root = workspace_root();
    let mut files = Vec::new();
    rust_sources(&root.join("src"), &mut files);
    rust_sources(&root.join("crates"), &mut files);
    assert!(
        !files.is_empty(),
        "no sources found under {}",
        root.display()
    );

    let mut offenders = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).expect("source is readable");
        for host in hosts_in(production_text(&source)) {
            if !ALLOWED_HOSTS.contains(&host.as_str()) {
                offenders.push(format!("{}: {host}", file.display()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "hosts hard-coded in production code:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_lockfile_has_no_git_sources_and_no_telemetry_or_updater_crates() {
    let lock =
        fs::read_to_string(workspace_root().join("Cargo.lock")).expect("Cargo.lock is readable");

    let git_sources: Vec<&str> = lock
        .lines()
        .filter(|l| l.trim_start().starts_with("source = \"git+"))
        .collect();
    assert!(
        git_sources.is_empty(),
        "git sources in Cargo.lock: {git_sources:?}"
    );

    let present: Vec<&str> = lock
        .lines()
        .filter_map(|l| l.strip_prefix("name = \"")?.strip_suffix('"'))
        .filter(|name| {
            BANNED_CRATES
                .iter()
                .any(|banned| name == banned || name.starts_with(&format!("{banned}-")))
        })
        .collect();
    assert!(
        present.is_empty(),
        "banned crates in Cargo.lock: {present:?}"
    );
}
