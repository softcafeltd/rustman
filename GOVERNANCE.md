# Governance

Rustman is an open source project stewarded by **SoftCafe IT Solution Ltd**. Our goal is to make it the best free, offline-first alternative to Postman, developed in the open under the [MIT License](LICENSE).

## Principles

- **Open.** Design discussion, code review, roadmap and releases happen in public on GitHub.
- **Free and local.** No paid tiers, no account, no telemetry. These are project invariants (see the README) and changing one needs the process below for a major decision.
- **Compatible.** Postman, cURL and OpenAPI files import and export without loss wherever the format allows.
- **Credit.** We keep the upstream copyright and credit the work this project builds on ([NOTICE.md](NOTICE.md)).

## Roles

**Steward.** SoftCafe IT Solution Ltd ([softcafesolution.com](https://softcafesolution.com/)) owns the repository and the release process, appoints maintainers, holds the project's accounts and decides when the project's invariants change.

**Maintainers.** Review and merge pull requests, triage issues, cut releases and enforce the [Code of Conduct](CODE_OF_CONDUCT.md). Maintainers are listed in [`.github/CODEOWNERS`](.github/CODEOWNERS).

**Contributors.** Anyone who sends an issue, a pull request, documentation or review. No permission is needed to start; see [CONTRIBUTING.md](CONTRIBUTING.md).

## Becoming a maintainer

Contributors with a sustained record of good changes and reviews can be invited by the existing maintainers. A candidate needs the agreement of the maintainers, and the steward confirms the appointment. A maintainer who is inactive for 12 months, or who steps down, moves to emeritus status and keeps credit in the history.

## Decisions

- **Routine changes** (bug fixes, small features, documentation): one maintainer approval and passing CI.
- **Significant changes** (new features, new dependencies, anything touching a saved format, the scripting API or the network surface): an issue with the design first, discussion in the open, and approval from at least one maintainer who did not write the change.
- **Major decisions** (changing a project invariant, the license, the governance, or the project's name or ownership): proposed as an issue open for at least 14 days, decided by the maintainers with the steward's consent, and the outcome recorded in the issue and in this file.

We prefer consensus. When there is none, the maintainers decide by majority, and the steward breaks a tie.

## Releases

The release workflow publishes a release on every push to `master`, after the tests pass and the Windows, macOS and Linux builds succeed. When the version in `Cargo.toml` has not been released yet, the release is stable and marked latest; otherwise it is a pre-release named `v<version>-build.<run>`. Maintainers cut a stable release by bumping the `Cargo.toml` version. Each stable release has an entry in [CHANGELOG.md](CHANGELOG.md), follows [Semantic Versioning](https://semver.org/) once the project reaches 1.0, and lists the SHA-256 hash of every download in its notes.

## Relationship with upstream

Rustman started as a fork of [rust-man-org/rustman](https://github.com/rust-man-org/rustman). This repository is an independent project with its own roadmap. The `upstream` git remote stays available, and maintainers may port upstream fixes when they fit the project's invariants, keeping the original authorship in the commit history. We do not promise parity with upstream.

## Changing this document

Changes to this file are pull requests and count as major decisions.
