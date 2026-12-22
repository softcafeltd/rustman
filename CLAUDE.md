# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Rustman is a native API client (iced GUI, no webview) in a Cargo workspace: the app in `src/` and library crates in `crates/`. `docs/DEVELOPMENT.md` is the maintainer's detailed architecture doc; read it before non-trivial changes. Project is maintained by SoftCafe IT Solution Ltd: contribution rules are in `CONTRIBUTING.md` (DCO sign-off with `git commit -s`, Conventional Commits, update `CHANGELOG.md`), decisions in `GOVERNANCE.md`, upstream credit in `NOTICE.md`. Keep upstream copyright in `LICENSE`.

## Commands

Rust 1.88+ (edition 2024, let chains). A C compiler and CMake are required (vendored libgit2/OpenSSL, bundled SQLite). The editor fork lives in `vendor/iced-code-editor`; the script engine is `boa_engine` from crates.io. This is an offline-first fork of Rustman, see `docs/plan/offline-postman.md` and `docs/SECURITY_AUDIT.md`.

- Run app: `cargo run`
- Release build: `cargo build --release`
- CLI runner: `cargo build --release -p rustman-cli`
- Test everything: `cargo test --workspace --all-targets`
- Test without the JavaScript engine: `cargo test --no-default-features -p rustman -p rustman-cli` (scripts then fail with a clear message; tests that run scripts are gated on `js-scripts`)
- Single test: `cargo test -p <crate> <test_name>`, or `cargo test <test_name>` for the app package
- Lint (CI-gated for `crates/*` only): `cargo fmt --check -p <crate>` and `cargo clippy -p <crate> --all-targets -- -D warnings`. The app package does not opt into `[workspace.lints]` yet, so workspace-wide fmt/clippy is informational in CI.

A plain `cargo build`/`cargo test` at the root covers only the app package; use `--workspace` or `-p` for the crates.

## Architecture

**Crates.** Everything below the UI is in `crates/` and none of it depends on iced. Dependencies point one way: `rustman-core` (domain model, ports, no I/O) depends on no other Rustman crate; `rustman-formats` (curl/Postman/OpenAPI import-export), `rustman-http` (reqwest transport, WebSocket), `rustman-js` (`ScriptHost` over boa, with the `pm.*` API), `rustman-store` (SQLite), `rustman-git` depend on core; `rustman-cli` and the app combine several. `rustman-testkit` is dev-only fixtures. Core defines ports (`HttpTransport`, `ScriptHost`, `WorkspaceStore`, ...) that the other crates implement.

**App (`src/`).** Elm-style iced app: one `AppState` (`src/app/mod.rs`), one `Message` enum (`src/message.rs`, split into families like `SidebarMsg`, `RequestMsg`, `GitMsg`), one `update` reducer that fans out to `src/app/update/*`, and `ui/` view code that only reads state and emits messages. `state/` holds runtime state, `services/` mostly re-exports the crates (so `crate::services::...` and `crate::domain::...` paths resolve into library crates), `jobs/` is per-tab generation/cancellation bookkeeping.

- Side effects never run in the reducer; they return `Task::perform(...)` and re-enter as messages. Background jobs are superseded, not raced: `JobManager::start` bumps a generation and results with a stale generation are dropped.
- Send flow (`app/request_ops.rs`): pre-request scripts run first on a blocking task (`AppMsg::PreRequestDone`), then `{{variables}}` are resolved (so `set_env` takes effect), then the transport sends, then test scripts run on the response on a blocking task (`AppMsg::TestsDone`) and the request is recorded to history. Scripts run in order: global, collection, folders, request (`rustman_core::script_chain`). Auth is resolved at send through `inherited_auth` (request, then folders, then collection).
- Persistence: SQLite is the source of truth, written via a dedicated `StoreThread` (UI never waits on it). Session autosave is debounced 1.5 s. Only one process may write a data directory. The git store is a version layer on top: one JSON file per collection, secrets stripped on write and restored from local values on read (`keep_local_secrets`). Commits are manual.
- Cargo feature `js-scripts` (default) gates `rustman-js` in the app and `rustman-cli`; without it the engine is `rustman_core::script::DisabledHost`. Features `mqtt` and `grpc` (default) gate MQTT connections and gRPC calls in `rustman-http`. `--no-default-features` must keep compiling and passing tests. There is no self-update and no code that opens a browser: `tests/offline_guard.rs` fails on hard-coded outside hosts, git dependencies and updater or telemetry crates.

## Testing notes

- `src/golden_tests.rs` pins every on-disk/exported format against `tests/fixtures/golden/`. A failure means a saved file changed shape: fix the code. Only for an intended format change: copy affected goldens to `legacy/<name>_<yyyy_mm>.json`, run `RUSTMAN_BLESS=1 cargo test` (refused when `CI` is set), rerun without it, and review the fixture diff. Never bless to make a refactor pass.
- Fuzz/property tests in `crates/rustman-formats/tests/fuzz_*.rs` and `crates/rustman-core/tests/fuzz_template.rs` are seeded and deterministic; scale with `RUSTMAN_FUZZ_CASES`.
- `crates/rustman-http/tests/wire.rs` checks raw bytes against a local one-shot server.

## Conventions and gotchas

- `unsafe_code` is forbidden in crates; `unreachable_pub` warns. Clippy pedantic subset lives in root `[workspace.lints]` and `clippy.toml`.
- Release profile uses `panic = "abort"`: parsers must never panic on input.
- `iced-code-editor` is vendored under `vendor/` (excluded from the workspace); there are no git dependencies. Do not add submodules, git dependencies or committed sibling path dependencies. Run `cargo deny check` after dependency changes.
- Collection ids are validated before becoming file names in the git store; a file that can't be read as a Rustman collection must never be overwritten or deleted.
- Packaging for Linux lives in `packaging/linux/`; the release workflow is `.github/workflows/release.yml`.
