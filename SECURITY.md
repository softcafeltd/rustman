# Security policy

Rustman keeps your data on your machine and makes no network call you did not ask for. We take reports that weaken that promise, or any other vulnerability, seriously.

## Supported versions

Security fixes go into the latest release and the `master` branch. Older releases are not patched; please upgrade.

| Version | Supported |
|---|---|
| Latest release (0.4.x) | Yes |
| Older releases | No |

## Reporting a vulnerability

Do not open a public issue, pull request or discussion for a vulnerability.

Report it privately through GitHub: open the [Security tab](https://github.com/softcafeltd/rustman/security) of the repository and choose **Report a vulnerability**. This creates a private advisory visible only to you and the maintainers.

Please include:

- the affected version and platform,
- a description of the issue and its impact,
- steps to reproduce, or a proof of concept,
- any suggested fix.

Do not include real credentials or private data in a report.

## What to expect

- We acknowledge a report within 5 working days.
- We confirm or dispute the issue, and share an assessment, within 14 days.
- We work with you on a fix and a disclosure date. We aim to release a fix within 90 days of the report, sooner for severe issues.
- We credit you in the advisory and the [changelog](CHANGELOG.md) unless you prefer to stay anonymous.

These are targets for a volunteer-maintained open source project, not a contractual commitment.

## Scope

In scope:

- the Rustman app and `rustman-cli`,
- the crates in `crates/`,
- the release workflow and the packaging files.

Examples of issues we want to hear about: secrets leaking into Git commits or exports, a script escaping its sandbox, a path traversal when importing or cloning, any unrequested network traffic, and memory-safety or parser crashes on crafted input.

Out of scope:

- vulnerabilities in third-party dependencies with no effect on Rustman (report those upstream; we track advisories with `cargo audit` and `cargo deny`),
- issues that need a malicious local user with write access to your data directory,
- secrets stored unencrypted in the local database, which is a documented decision (see [docs/SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md), finding F11).

## Security design

[docs/SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md) records what was reviewed: the network surface, telemetry, the dependency tree and the script sandbox. The test `tests/offline_guard.rs` keeps outside hosts, git dependencies and updater or telemetry crates out of the build.
