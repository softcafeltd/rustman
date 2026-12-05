# Usability and robustness round: variable safety, in-app runner, network robustness

*Living document. First implementation step: copy this file to `docs/plan/usability-round.md` and keep it updated. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published.*

Last updated: 2026-12-02 · **2 / 3 phases done** (W1 and N2 done; R3 in review: built and tested, one exit criterion needs a person at the machine)

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|-------|------|--------|--------|------------|
| W1 | Variable safety | DONE | none | none |
| N2 | Network robustness | DONE | none | none |
| R3 | Collection runner in the app | IN REVIEW | none | W1 (reuses the unresolved check) |

Order: W1, N2, R3. W1 and N2 are independent; R3 last because it is the largest and benefits from W1's warnings.

## Context
Rustman is a Postman replacement that must work offline. Gaps found by reading the code:
- A missing or misspelled `{{variable}}` is sent as literal text with no warning (`crates/rustman-core/src/template.rs` leaves unknown names as written; `src/ui/request/url_bar.rs:303` previews only the expansion).
- No global variable scope; `pm.globals` lasts one run (D7).
- Network: only env-var proxies, no custom CA, no client certificate, global timeout only (`crates/rustman-http/src/client.rs:14,40`, `docs/DEVELOPMENT.md` rough edges). `TlsOptions` is `Copy` with three fields; settings page `src/ui/settings/network.rs` has only the TLS switches.
- No way to run a collection from the app; `rustman-cli` does it (`crates/rustman-cli/src/main.rs:run`) with the per-request prep inline (inherited auth, script chains, layered scope, applying variable changes), so the app cannot share it.

## Decisions log

| # | Decision | Rationale | Status |
|---|----------|-----------|--------|
| D26 | An unresolved `{{name}}` does not block a send. It is shown in the URL preview line, and listed in a one-line notice on the response after the send | Postman parity; blocking would break intentional literal braces and scripts that set the variable in pre-request | AGREED |
| D27 | A name is "unresolved" only after pre-request scripts ran, using the final scope (environment over collection over global), ignoring `{{$dynamic}}` names | A script may define it; dynamic ones are generated | AGREED |
| D28 | Global variables: a persisted list on the workspace (new SQLite table via migration), lowest precedence, edited from a "Globals" entry beside Environments; `pm.globals` reads and writes it | Postman parity and the open item in D7 | AGREED |
| D29 | `{{` autocomplete only in the URL bar and kv value cells, offering names from the layered scope | Highest value, bounded work; no autocomplete in the body editor | AGREED |
| D30 | Per-request timeout: `timeout_ms: Option<u32>` on `SavedRequest`/tab, serde default, under Settings tab of the request; `None` uses the global | Smallest change; no migration (D14) | AGREED |
| D31 | Proxy: explicit URL + bypass list in Settings, Network; when set it replaces env proxies; empty means today's behavior | Env proxies stay the default | AGREED |
| D32 | Custom CA = a PEM file path added to the trust roots; client certificate = PEM cert + key path (or PKCS#12 later), optional passphrase kept like other secrets; stored per workspace not per host | Common corporate need; per-host mapping deferred | AGREED |
| D33 | Cookies: a "Clear cookies" action only (rebuild the client); no cookie viewer | The reqwest jar is opaque; a viewer needs a new dependency (`reqwest_cookie_store`) and `cargo deny` review | SUPERSEDED by `everyday-parity.md` E9 (2026-12-05): a Cookies dialog over a shared in-memory jar (`rustman_http::CookieJar`) replaces "Clear cookies" |
| D34 | The per-request run step moves out of `rustman-cli` into `rustman_core` (`batch::run_step`) and is used by CLI and app, so both behave the same | One loop, one set of rules (auth inheritance, chains, variable carry-over) | AGREED |
| D35 | The in-app runner streams results to the UI one request at a time (iced `Task::run` over a channel), is cancellable, and records nothing in History unless asked | UI never blocks; no history spam | AGREED |

---

# Phase W1: Variable safety
Status: DONE · Blocks: none · Depends on: none · Est: 4-5 days

- [x] W1.1 `template::unresolved_names(text, env) -> Vec<String>`: names in `{{ }}` not defined, excluding `$dynamic`; unit tests incl. whitespace, nested braces, duplicates
- [x] W1.2 `ResolvedRequest::unresolved()` over URL, params, headers, auth, body, path variables
- [x] W1.3 URL bar: second line under the field lists unresolved names in the warning color (extend `expanded_url`, `src/ui/request/url_bar.rs:303`)
- [x] W1.4 After a send, if names stayed unresolved, show a dismissible notice above the response ("Not set: token, region"), D26/D27
- [x] W1.5 Global scope: migration 7 (`globals` table, one row with `variables_json`, `crates/rustman-store/src/globals.rs`), `AppState.globals`, `Change::PutGlobals`, "Globals…" dialog reusing the Variables dialog view (`src/ui/layout/dialogs/variables.rs`)
- [x] W1.6 Layer globals under collection variables in `domain::environment::layered`; `pm.globals` seeded from and written back to the store (prelude `globals` scope, `crates/rustman-js/src/prelude.js`; new `Effect::SetGlobal`/`UnsetGlobal`)
- [x] W1.7 Postman import of a globals file (`*.postman_globals.json`) next to environment import
- [x] W1.8 `{{` completion in the URL bar and in param and header values from the layered scope plus the dynamic names (D29). Shown as a strip of name buttons under the URL bar with a close button, not a floating popup; a click finishes the placeholder. Keyboard acceptance (Tab/Enter) is not done: the URL bar and the kv cells do not route those keys to the app. Param and header values complete at their end, since a text input's cursor is not visible to the app
- [x] W1.9 CLI: `rustman-cli run` prints a warning per request with unresolved names and `--strict` makes it a failure

## 1. Backend Architecture
- Pure functions in core; globals in `AppState`, applied in `effective_env_for` (`src/app/mod.rs`).
## 2. Database Schema & Flyway Migrations
- Repo convention overrides Flyway (D6): new numbered rusqlite migration in `crates/rustman-store/src/schema.rs` `MIGRATIONS`; update `db_schema.json` and `db_rows.json` goldens deliberately.
## 3. Frontend Integration Requirements
- URL bar warning line, response notice, Globals dialog, autocomplete popup.

### Exit criteria
- [x] Tests for each precedence pair including globals (`environment::tests::globals_sit_under_the_collection_and_the_environment`); golden diff reviewed (`db_schema.json` gains the `globals` table only); old DB migrates (`aug_2026_database_upgrades_to_golden_schema_and_loads`)
- [x] A request with a typo'd variable shows the warning before and after send (`url_bar::tests`, `request_ops::tests::names_nothing_defines_are_reported_after_the_send_and_a_script_can_define_them`)
- [x] `cargo test --no-default-features -p rustman -p rustman-cli` passes

Notes: `pm.globals` now reads and writes the stored globals (new `Effect::SetGlobal` / `UnsetGlobal`, `ScriptChain.globals`); unsetting a global with an initial value clears its current value, as for collection variables. The CLI reads the app's globals when it reads the app's data, carries script changes across the run and does not save them. `rustman-cli run --strict` fails a request with an undefined variable; without it the name is printed as `not defined: {{name}}` and, in `--json`, as `unresolved`. Not checked by eye: the warning line, the response notice, the completion strip, the Globals dialog and the Globals button.

---

# Phase N2: Network robustness
Status: DONE · Blocks: none · Depends on: none · Est: 4-6 days

- [x] N2.1 Per-request timeout (D30): `timeout_ms` on `SavedRequest`, `Request` (and its borrowed serializer), the tab (`timeout_text`) and `TabSnapshot`, skipped on write when unset, so no golden changed. A new Settings tab on the request edits it; `AppState::timeout_for` uses it when it is at least a second, else the global one; the CLI does the same per request (`Runner::with_timeout`)
- [x] N2.2 `ClientOptions { tls, ca_pem, client_cert, proxy }` beside `TlsOptions`, which stays `Copy` (less churn than planned); `try_build_client_with` merges the CA bundle into the system roots (`tls_certs_merge`), loads the client identity from the cert and key PEM files, and uses an explicit proxy instead of the environment's, loopback always direct. Errors name the file or URL and why; files over 1 MB are refused
- [x] N2.3 Settings, Network & TLS: Certificates (CA, client certificate, client key, each with Browse…) and Proxy (URL, skip list) sections edit a draft; Apply builds a client first and only then puts the settings in use, otherwise it shows why and the old client stays; Revert drops the draft. Saved in the session (`network`, skipped when empty). Encrypted keys and PKCS#12 are not supported; a proxy login goes in the URL and is stored like other secrets (D10)
- [x] N2.4 "Clear cookies" button: rebuild the client (D33)
- [x] N2.5 Status bar chip ("Proxy on", "Private CA", or both) while a proxy or custom CA is in use; a click opens Network & TLS
- [x] N2.6 CLI flags: `--cacert`, `--cert`, `--key`, `--proxy`, `--no-proxy`; `--cert` without `--key` and unreadable files exit with status 2 and say why
- [x] N2.7 `crates/rustman-http/tests/tls.rs` against local servers: a rustls server signed by a test CA is refused without `ca_pem` and accepted with it; a server requiring a client certificate is refused without one and accepted with it; an HTTP proxy stub receives absolute-form requests; loopback and listed hosts skip it. Test-only certificates in `crates/rustman-http/tests/fixtures/tls` (100-year validity, no CA key kept)
- [x] N2.8 `tests/offline_guard.rs` passes (it flagged a placeholder proxy host and a doc example, both reworded); no dependency was added, so `cargo deny` is unchanged

## 1. Backend Architecture
- All in `rustman-http`; the app builds the client from settings at boot and on change.
## 2. Database Schema & Flyway Migrations
- None for settings (session JSON, serde defaults). Request timeout rides in the request JSON (D14).
## 3. Frontend Integration Requirements
- Settings, Network & TLS page sections; request Settings tab timeout field; status chip.

### Exit criteria
- [x] Wire tests above pass (on this Windows machine; Linux CI is part of Q7.2 in the offline plan)
- [x] A bad PEM path gives a readable error and leaves the old client in place (`network::tests::a_refused_apply_keeps_the_settings_in_use_and_says_why`)
- [x] Golden fixtures changed only where intended: none changed in N2, since every new field is skipped when unset

Not checked by eye: the Settings tab, the Certificates and Proxy sections, Clear cookies and the status chip.

---

# Phase R3: Collection runner in the app
Status: IN REVIEW · Blocks: none · Depends on: W1 · Est: 6-8 days

- [x] R3.1 `rustman_core::batch` (D34): `Batch { env, globals, collection_vars, global_scripts }` with `run_step(runner, host, collection, groups, saved) -> Step { outcome, run }`, plus `Outcome`, `TestOutcome`, `Report` and `failures` moved from the CLI. The CLI runs over it; its 16 tests pass unchanged
- [x] R3.2 `src/state/runner.rs` (`RunnerState`, `RunItem`, `RunResult`, `RunOptions`, `RunPhase`) and `RunnerMsg`; "Run…" in collection and folder menus
- [x] R3.3 The run is a worker on the blocking pool with its own current-thread runtime, streaming `StepStarted`, `StepDone` and `Finished` through `Task::run`; a generation number on `RunnerState` (not `JobManager`, which is per tab) drops results of a replaced run; a `CancellationToken` stops it between and during requests
- [x] R3.4 `src/ui/runner.rs`: a large modal page like Settings, with the request list (status, method, name, time, tests passed of total), a detail pane (URL, status, error, undefined variables, tests, console, first 64 KB of the body), a summary line, Run / Run again, Stop and Run failed again
- [x] R3.5 Options: delay between requests, stop at first failure, environment (default the active one, or none), and a name filter. Not persisted: they reset each time the runner opens (deviation from the plan, kept small on purpose)
- [x] R3.6 "Keep variable changes" (default on): when the run ends or is stopped, what scripts set is saved to the chosen environment, the globals and the collection's variables
- [x] R3.7 "Save results…" writes `Report` JSON, the same shape as `rustman-cli run --json`
- [x] R3.8 Tests in `src/app/update/runner.rs` against local servers: order and script carry-over kept after the run, stop at first failure and run failed again, folder scope and filter, stale results dropped, Stop and Close cancel, the view builds. Plus `batch::tests` with a fake transport. CLI and app parity is by construction (both call `Batch::run_step`) rather than a separate test

## 1. Backend Architecture
- `crates/rustman-core/src/batch.rs` (new), `src/app/runner_ops.rs` (new), `src/app/update/runner.rs` (new), `src/state/runner.rs` (new).
## 2. Database Schema & Flyway Migrations
- None; run options live in the session JSON (serde defaults).
## 3. Frontend Integration Requirements
- New runner page/panel reusing `components::` tables and the response Tests/Console views.

### Exit criteria
- [ ] Running a 20-request collection keeps the UI responsive; Stop ends within one request (the work is off the UI thread and Stop cancels the request in flight, tested in code; responsiveness needs a person at the machine)
- [x] CLI and app produce the same pass/fail results on the same fixture (shared `Batch::run_step`)
- [x] `--no-default-features` build passes

---

## Verification
- Per phase: `cargo test --workspace --all-targets --no-fail-fast` (two known Windows-only failures: git identity, loopback proxy), `cargo test --no-default-features -p rustman -p rustman-cli`, `cargo clippy -p <crate> --all-targets -- -D warnings` and `rustfmt --check` on touched crate files, `cargo deny check` after dependency changes.
- Close the running app before building (`rustman.exe` lock).
- Manual smoke (user): typo a variable and see the warning; add a global and use it from a script; point at a local TLS server with a private CA; run a collection from the sidebar and stop it midway.

## Critical files
- core: `crates/rustman-core/src/{template.rs,run.rs,script.rs,domain/environment.rs,domain/collection.rs}`, new `batch.rs`
- http: `crates/rustman-http/src/client.rs`, `crates/rustman-http/tests/wire.rs`
- store: `crates/rustman-store/src/schema.rs`
- js: `crates/rustman-js/src/prelude.js`
- cli: `crates/rustman-cli/src/{main.rs,args.rs,report.rs}`
- app: `src/app/{mod.rs,request_ops.rs,session.rs}`, `src/ui/request/url_bar.rs`, `src/ui/settings/network.rs`, `src/ui/sidebar/collections/menu.rs`, `src/state/tabs.rs` (`TabSnapshot::from`)
- docs: `docs/DEVELOPMENT.md` (roadmap items 4 and 5 done), `readme.md`, `docs/plan/usability-round.md`
