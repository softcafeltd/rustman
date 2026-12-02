# Contributing to Rustman

Thank you for helping make Rustman a better free, offline-first API client. Rustman is maintained by SoftCafe IT Solution Ltd and the community. By taking part you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## Ways to contribute

- **Report a bug** with the [bug report form](https://github.com/softcafeltd/rustman/issues/new?template=bug_report.yml).
- **Suggest a feature** with the [feature request form](https://github.com/softcafeltd/rustman/issues/new?template=feature_request.yml).
- **Ask a question or share an idea** in [Discussions](https://github.com/softcafeltd/rustman/discussions).
- **Report a vulnerability** privately, as described in [SECURITY.md](SECURITY.md). Do not open a public issue for it.
- **Send code, tests or documentation** as a pull request.

## Before you start

- Bug fixes can go straight to a pull request.
- New features and behavior changes start with an issue. Agree on the design there before you write code, so no effort is wasted.
- Check [ROADMAP.md](ROADMAP.md) and the plans in [docs/plan](docs/plan) to see what is already in progress.
- Read [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for the architecture before a non-trivial change.

## Set up

You need Rust 1.88 or newer, a C compiler and CMake. On Linux, also install the system libraries listed in the [README](readme.md#linux-system-dependencies).

```sh
git clone https://github.com/softcafeltd/rustman
cd rustman
cargo run
```

Checks to run before you push:

```sh
cargo test --workspace --all-targets
cargo test --no-default-features -p rustman -p rustman-cli
cargo fmt --check -p <crate>
cargo clippy -p <crate> --all-targets -- -D warnings
```

Use the crate you changed for `<crate>`. CI enforces `fmt` and `clippy` for everything under `crates/`. If you change dependencies, also run `cargo deny check`.

## Project rules

- **Offline first.** Rustman makes no network call the user did not ask for: no telemetry, no update check, no link that opens a browser. `tests/offline_guard.rs` fails when an outside host, a git dependency or an updater or telemetry crate appears. Do not work around it.
- **Layering.** Library crates under `crates/` never depend on `iced`. Dependencies point one way, from the app and CLI down to `rustman-core`.
- **Saved formats are stable.** `src/golden_tests.rs` pins every on-disk and exported format. A golden failure means a saved file changed shape: fix the code. Update a golden only for an intended format change, with the process in [CLAUDE.md](CLAUDE.md#testing-notes), and explain it in the pull request.
- **Never panic on input.** Release builds use `panic = "abort"`, so parsers must handle any bytes.
- **No `unsafe` code** in crates.
- **Tests.** Every fix comes with a test that fails without it. New behavior comes with tests for the behavior.
- **Style.** Idiomatic, readable Rust with clear names. Comment only where the reason is not obvious from the code. No dead code.
- **No new git dependencies or submodules.**

## Pull requests

1. Fork the repository and create a branch from `master`.
2. Keep the change focused: one fix or feature per pull request.
3. Add tests and update the documentation, including [CHANGELOG.md](CHANGELOG.md) under `Unreleased`.
4. Sign off every commit (see below).
5. Open the pull request and fill in the template. CI must pass.
6. A maintainer reviews it. Expect questions and requests for changes; they are part of the process.

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/), for example `fix: keep cookies across redirects` or `feat: add collection runner`.

## Developer Certificate of Origin

Rustman uses the [Developer Certificate of Origin](https://developercertificate.org/) (DCO) instead of a contributor license agreement. By signing off a commit you state that you wrote the change or have the right to submit it under the project's [MIT license](LICENSE).

Add a `Signed-off-by` line with your real name and email by committing with `-s`:

```sh
git commit -s -m "fix: handle empty multipart field"
```

```
Signed-off-by: Your Name <you@example.com>
```

To sign off commits you already made, run `git rebase --signoff master` and force-push your branch. Contributions are licensed under the MIT license, the same as the project: inbound equals outbound, and you keep the copyright in your work.

## AI-assisted contributions

Pull requests made with AI coding tools are welcome. The contributor is responsible for every line: you must understand the change, have run it, and be able to defend it in review. AI-assisted work is held to the same bar as any other, and unreviewed generated output will be closed.

## Security

Never include real credentials, tokens or private collections in issues, tests or fixtures. See [SECURITY.md](SECURITY.md) for reporting vulnerabilities.
