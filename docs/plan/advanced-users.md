# Plan: Rustman for advanced users

> Living document. Update the status of each phase as work lands. Legal status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`.
> A phase cannot be marked `DONE` until every exit-criteria box in it is ticked.
> Task IDs are stable once published; do not renumber. Cite them in commits (`TA2.4`, `MK1.3`).
> To resume: read the dashboard, take the next unblocked phase in the order below.

Location: `docs/plan/advanced-users.md`.

Last updated: 2026-12-23
Overall: 33 / 34 phases done (TA1-TA6, PF1, PF2, PF4, SV1-SV3, MK1-MK4, CP1-CP4, PE1-PE4, FL1-FL3, PR0-PR5). PF3 is IN REVIEW: all tasks are done and committed (`0b47e4a`); one exit criterion needs the running app (UI frame time under load).
Next: nothing left to build; what remains is checking by hand. SV1 still needs the manual keyring checks in the smoke checklist (real OS keyrings, Linux build with vendored libdbus). Close PF3 with the manual frame-time check from the smoke checklist whenever the app is at hand.

## Progress dashboard

Order of work (decision 1): TA, then PF1, then SV, MK, CP, PF2-PF4, FL, PE, PR. Each phase lands as its own commit on `dev`.

### Track TA: Test automation (first)

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| TA1 | Flow control in scripts: `setNextRequest`, `skipRequest` | DONE | FL1 | G1 |
| TA2 | `pm.sendRequest` | DONE | none | G1 |
| TA3 | JSON Schema and OpenAPI contract checks | DONE | MK4 | G1, G2 |
| TA4 | Snapshot baselines and regression diff | DONE | none | G1, G3 |
| TA5 | Reports: JUnit, HTML, JSON to file | DONE | PF4, FL3 | G1 |
| TA6 | Runner robustness: retries, rerun failed, saved run results | DONE | none | G1, G3 |

### Track PF: Performance

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| PF1 | Timing waterfall (DNS, connect+TLS, TTFB, download) | DONE | PF2 | G1 |
| PF2 | Load engine (`core::load` + `rustman-load`) | DONE | PF3, PF4 | PF1 |
| PF3 | Load panel in the app with live charts | IN REVIEW | none | PF2 |
| PF4 | `rustman-cli load` with thresholds | DONE | none | PF2, TA5 |

### Track SV: Secrets vault and safety

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| SV1 | Secrets encrypted at rest, key in OS keyring | DONE | CP2 | G1, G2, G3, G4 |
| SV2 | Protected environments | DONE | none | G1 |
| SV3 | Secret hygiene: redaction and leak warnings | DONE | none | SV1 |

### Track MK: Local mock server

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| MK1 | `rustman-serve` crate and mock engine | DONE | MK2-MK4, CP1 | G1, G2 |
| MK2 | Dynamic responses: templates and request echo | DONE | none | MK1 |
| MK3 | Mocks panel in the app, `rustman-cli mock` | DONE | none | MK1 |
| MK4 | Mock from OpenAPI schemas | DONE | none | MK1, TA3 |

### Track CP: Traffic capture proxy

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| CP1 | Forward proxy: plain HTTP capture, CONNECT pass-through | DONE | CP2, CP3 | MK1 |
| CP2 | HTTPS interception with a local root CA | DONE | CP4 | CP1, SV1, G4 |
| CP3 | Capture inspector: replay, edit, save, HAR | DONE | CP4 | CP1, PE4 |
| CP4 | Breakpoints and rewrite rules | DONE | none | CP3 |

### Track FL: Request flows (new concept)

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| FL1 | Flow model, storage and engine | DONE | FL2, FL3 | TA1, G3 |
| FL2 | Flow canvas editor with live run | DONE | none | FL1 |
| FL3 | `rustman-cli flow` | DONE | none | FL1, TA5 |

### Track PE: Power editing

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| PE1 | Workspace find and replace | DONE | none | G1 |
| PE2 | Multi-select and bulk actions in the tree | DONE | none | G1 |
| PE3 | Compare across environments; variable matrix | DONE | none | G1 |
| PE4 | HAR import and export | DONE | CP3 | G1 |

### Track PR: Protocols

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| PR0 | Explicit request protocol field | DONE | PR1-PR5 | G1, G3 |
| PR1 | Server-Sent Events stream view | DONE | none | PR0 |
| PR2 | Socket.IO | DONE | none | PR0 |
| PR3 | MQTT | DONE | none | PR0, G2 |
| PR4 | gRPC unary (proto files and reflection) | DONE | PR5 | PR0, G2 |
| PR5 | gRPC streaming (server, client, bidi) | DONE | none | PR4 |

### Gates

| Gate | Condition | Status |
|---|---|---|
| G1 | Plan approved by maintainer | met (2026-12-05) |
| G2 | `cargo deny check` passes after each new dependency (PF1 `tower` default-features off, PF2 `tokio-util` and the new path crate `rustman-load`, PF3 iced `canvas` feature: run result in Verification) (per phase: TA3 `jsonschema`; SV1 `keyring`, `chacha20poly1305`; MK1 `hyper` server + `hyper-util`; CP2 `rcgen`, `tokio-rustls`; PR3 `rumqttc`; PR4 `tonic`, `prost`, `prost-reflect`, `protox`) | met (2026-12-23): advisories, bans, licenses and sources ok. RUSTSEC-2026-0706 (`git2`) is ignored in `deny.toml` with its reason |
| G3 | Golden fixture diffs reviewed for each format change (TA4, TA6, SV1, FL1, PR0); legacy copies kept as `legacy/<name>_<yyyy_mm>_<phase>.json` | met so far: TA4, TA6 (`_ta6`), PF2 (`db_schema_2026_12_pf2.json`, additive `load_runs`), FL1 (`db_schema_2026_12_fl1.json`), SV1 (`db_schema_2026_12_sv1.json`, additive `vault_meta`), SV2 (`db_schema_2026_12_sv2.json`, `environments_2026_12_sv2.json`, additive `protected` and `color`), SV3 (`db_schema_2026_12_sv3.json`, `environments_2026_12_sv3.json`, additive `allowed_hosts`), MK1 (`db_schema_2026_12_mk1.json`, additive `mocks`); PR0, PR2, PR3 and PR4 (`saved_request_protocols_2026_12_pr2.json`, `_pr3`, `_pr4`, additive) |
| G4 | Security review written into `docs/SECURITY_AUDIT.md` for SV1 (key handling, migration) and CP2 (CA generation, key storage, trust install) before either merges | Met: SV1 and CP2 (2026-12-22) |
| G5 | `tests/offline_guard.rs` green after every phase; every listener binds `127.0.0.1` only | standing |

### Cross-track dependencies

| From | To | Why |
|---|---|---|
| TA1 | FL1 | Flow engine reuses next-request semantics and loop guard |
| TA3 | MK4 | Schema handling (OpenAPI `$ref` resolution) shared |
| TA5 | PF4, FL3 | One report writer for runs, load and flows |
| PF1 | PF2 | Load metrics read per-request timings |
| MK1 | CP1 | Shared listener, request log and shutdown in `rustman-serve` |
| SV1 | CP2 | CA private key encrypted with the vault key |
| PE4 | CP3 | HAR export of captures uses `rustman-formats::har` |

## Context

Rustman covers Postman everyday parity (`docs/plan/everyday-parity.md`, 9/9 done) and the deep Postman features (`docs/plan/offline-postman.md`). Advanced users (backend developers, QA automation, SRE/perf, security testers) still leave the app for: scripted flow control, contract testing, CI reports, load testing, mocking a backend, inspecting real traffic, chaining requests visually, bulk edits, and non-HTTP protocols. The goal is a single offline-first tool that covers the whole API lifecycle: design check, mock, debug, capture, test, load, automate in CI. Constraints stay: no outside hosts, no telemetry, listeners on localhost only, `--no-default-features` must compile, parsers never panic (`panic = "abort"`).

### Audit findings

- Flow control was stubbed: `pm.execution.setNextRequest`, `skipRequest`, `postman.setNextRequest` called `unsupported`, and `Batch::run_step` ran requests strictly in order. RESOLVED by TA1 (`crates/rustman-core/src/batch.rs` `Plan`, `crates/rustman-js/src/prelude.js` `setNextRequest`).
- `pm.sendRequest` failed with "not available offline" and `ScriptHost::run` had no fetch port. RESOLVED by TA2 (`crates/rustman-core/src/script.rs` `ScriptFetch`/`FetchHandle`, `crates/rustman-http/src/fetch.rs`, `crates/rustman-js/src/native.rs` `__fetch`).
- `pm.response.to.have.jsonSchema` fails (`crates/rustman-js/src/prelude.js:610-611`). No-code checks have 8 ops, none for schemas (`crates/rustman-core/src/checks.rs:81-103`).
- CLI output was table or `--json` to stdout only; RESOLVED by TA5 (`--reporter`, `--out`) and PF4 (`rustman-cli load`). Was: (`crates/rustman-cli/src/report.rs:9-53`, flags `crates/rustman-cli/src/args.rs:14-31`): no JUnit for CI, no file output.
- No retries, no persisted run results: `RunnerState` lived in memory (`src/state/runner.rs:10-23`). RESOLVED by TA6 (retries in the transport, `runs` and `run_items` tables).
- Timing was one number: RESOLVED by PF1 (`Timings` on responses). It was `Execution.duration` (`crates/rustman-core/src/run.rs:128-131`), `HttpResponse.duration_ms`. No DNS/connect/TLS/TTFB split.
- No load testing anywhere: RESOLVED by PF2-PF4 (`rustman-load`, load panel, `rustman-cli load`). `Runner` is already `Clone` over a shared reqwest `Client` (`crates/rustman-core/src/run.rs:135`, `crates/rustman-http/src/transport.rs:19`), so concurrency is cheap.
- Secrets are plaintext in SQLite by decision D10 (`docs/plan/offline-postman.md:87`), file mode 0600 on Unix only (`crates/rustman-store/src/schema.rs:27-49`); on Windows nothing restricts them. `rustman_core::secrets` already knows which fields are secrets (`crates/rustman-core/src/secrets.rs:12-99`).
- No environment safety: nothing stops a runner pass against production.
- Saved examples exist (`crates/rustman-core/src/example.rs:22-30`) but nothing serves them.
- `hyper` 1.9 is already in the lockfile through reqwest (`Cargo.lock:2298`): a server needs its `server` feature, not a new HTTP stack.
- `tests/offline_guard.rs:4-13` allows `127.0.0.1` and `localhost`, so local listeners pass the guard.
- WebSocket is inferred from the URL scheme (`src/state/tabs.rs:891`); there is no protocol field, so gRPC, MQTT and Socket.IO need one.
- `application/grpc` appears only as a header suggestion (`src/ui/request/headers.rs:46`).
- No search across requests; the command palette searches names and history only (`src/ui/command_palette/search.rs`).
- Store migrations: chain of 8 in `crates/rustman-store/src/schema.rs:13-22` tracked by `PRAGMA user_version`. Now 15: 9 contracts, 10 baselines, 11 runs, 12 load_runs, 13 flows, 14 vault_meta, 15 environment protection, 16 environment allowed hosts, 17 mocks.

## Decisions log

| # | Decision | Rationale | Status |
|---|---|---|---|
| 1 | All 8 areas in scope; order TA, PF1, SV, MK, CP, PF2-4, FL, PE, PR | Maintainer choice: test automation first | AGREED (2026-12-05) |
| 2 | Listeners (mock, proxy) bind `127.0.0.1` only, off by default, started by the user | Maintainer choice; keeps offline policy | AGREED (2026-12-05) |
| 3 | Secrets at rest: random 256-bit data key in the OS keyring (`keyring` crate), values sealed with XChaCha20-Poly1305 | Maintainer choice; reverses D10 | AGREED (2026-12-05) |
| 4 | gRPC: unary, then server/client/bidi streaming | Maintainer choice | AGREED (2026-12-05) |
| 5 | Load testing in app and CLI, one engine shared by both (model and metrics in `rustman-core`, executor in `rustman-load`, see 23) | Maintainer choice; CI gets thresholds and exit codes | AGREED (2026-12-05), implemented in PF2-PF4 |
| 6 | Schema migrations continue the `schema.rs` chain (9, 10, ...), not Flyway files | Same as everyday-parity decision 13: embedded SQLite with an established chain | AGREED (2026-12-17), followed by migrations 9-17; a later phase takes the next free number when it lands, so numbers written in phases below are drafts |
| 7 | Mock server and proxy share one new crate `rustman-serve` (hyper server), depending on core only | One listener implementation, one shutdown path, testable without iced | AGREED (2026-12-22), implemented in MK1. Matching and answering are pure and live in `rustman-core::mock`; `rustman-serve` only listens |
| 8 | `pm.sendRequest` goes through a synchronous `ScriptFetch` port carried by `ScriptChain`/`ScriptInput` as a `FetchHandle` (so `ScriptHost::run` keeps its signature); `rustman-http::TransportFetch` drives the shared client on its own 2-thread runtime (the runner's runtime is current-thread and its thread blocks while scripts run, so `Handle::block_on` would deadlock); max 20 calls per script, each given the time left of the 15 s deadline | Scripts run on blocking threads already; no async inside boa | AGREED (2026-12-06), implemented in TA2 |
| 9 | `setNextRequest(name or id)` jumps within the current run; `null` stops; a run stops with an error after `10 × request count` steps | Postman semantics plus a loop guard | AGREED (2026-12-05), implemented in TA1 |
| 10 | JSON Schema via `jsonschema` crate with default features off (no remote `$ref` fetch); remote refs are an error | Offline; draft 2020-12 support | AGREED (2026-12-06), implemented in TA3 |
| 11 | Baselines stored in a new `baselines` table, never in git files; ignore rules (JSONPath list, header names) stored on the collection | Snapshots can be large and contain data; rules are shareable | AGREED (2026-12-06), implemented in TA4 |
| 12 | Timings measured with reqwest `dns_resolver` and `connector_layer` wrappers; reused connections report DNS/connect as `None`; TLS is included in connect (reqwest does not expose it apart) | No fork of reqwest; honest about pooling | AGREED (2026-12-17), implemented in PF1 |
| 13 | Load engine uses a fixed log-bucket histogram in core (no dep), at most 0.8 % relative error | Small, deterministic, testable, integer only | AGREED (2026-12-17), implemented in PF2 |
| 23 | The load executor lives in a new crate `rustman-load` (depends on core, tokio), model and metrics stay in `core::load` | Core has no async runtime; keeps core I/O-free | AGREED (2026-12-17), implemented in PF2 |
| 14 | Keyring unavailable (headless Linux without Secret Service): secrets stay plaintext, a persistent warning shows, setting "Require vault" refuses to start instead | Never lose data; user chooses strictness | AGREED (2026-12-22); in the app "refuses to start" is implemented as opening read-only with the reason, and the setting is labelled "Require encryption" |
| 15 | Vault migration copies `rustman.db` to `rustman.db.pre-vault` before encrypting in one savepoint | Recoverable if the keyring entry is lost mid-migration | AGREED (2026-12-22) |
| 24 | SV1 also seals the credential fields of tabs saved in the session; history snapshots stay for SV3.1 | Unsaved drafts hold the same tokens as saved requests | AGREED (2026-12-22) |
| 25 | The vault binds to the database file (a process-wide registry keyed by the path SQLite reports), not to a connection; `keyring` 3.6 rather than 4.x | Every `&Connection` reader (git jobs, tests, the CLI) then seals and opens the same way without changing their signatures; 3.6 is one crate with the features named in SV1.1, 4.x splits stores into separate crates | AGREED (2026-12-22) |
| 26 | Which params and headers a mock route must match is kept in the mock's options, by request id and name, not as a flag on the param and header rows | No change to the saved request format, the git files or the Postman export for something only the mock reads | AGREED (2026-12-22), implemented in MK1 |
| 16 | Proxy root CA: generated per data directory with `rcgen`, private key sealed with the vault key, never installed automatically; user exports the PEM and installs it | No silent trust changes on the machine | AGREED (2026-12-22), implemented in CP2; no plaintext fallback |
| 17 | Capture buffer in memory: 5 000 exchanges or 200 MiB, oldest dropped; nothing captured is persisted unless saved | Captures hold other apps' secrets | AGREED (2026-12-22), implemented in CP1 (`CaptureBuffer`) |
| 18 | Flows are a new top-level item per collection, stored as JSON in a `flows` table and as `flows/<id>.json` in the git store; not exported to Postman | Postman has no equivalent; native format only. A Postman export of a collection with flows says they are left out | AGREED |
| 19 | New `protocol` field on `SavedRequest` (`Http` default, skipped when default); WebSocket still inferred from `ws://`/`wss://` when absent | Old files unchanged; explicit for new kinds | AGREED |
| 20 | gRPC and MQTT behind Cargo features `grpc` and `mqtt`, both default-on; `--no-default-features` drops them with a clear message | Slim builds stay possible; heavy dep trees isolated | AGREED |
| 21 | Socket.IO implemented over the existing tokio-tungstenite client (Engine.IO v4 framing in `rustman-http`), no new crate | Protocol is small; avoids a dependency | AGREED |
| 22 | `.proto` parsing with `protox` (pure Rust), no `protoc` binary needed | Build and runtime stay self-contained | AGREED |

---

## Phase TA1: Flow control in scripts

Status: DONE · Blocks: FL1 · Depends on: G1 · Est: 2 days

### 1. Backend architecture
- [x] TA1.1 `rustman-core::script::Effect`: add `NextRequest(Option<String>)` and `SkipRequest`.
- [x] TA1.2 `prelude.js`: implement `pm.execution.setNextRequest`, `pm.execution.skipRequest`, `postman.setNextRequest` as effects; remove their `unsupported` calls.
- [x] TA1.3 `ScriptsOutcome` carries `next: Option<Next>` (`Default`, `Jump(String)`, `Stop`) and `skipped: bool`. `skipRequest` in pre-request means no send, outcome marked skipped.
- [x] TA1.4 New `batch::Plan` (`Plan::advance` and `Plan::follow`; not named `next`, which clippy confuses with `Iterator::next`): walks an ordered request list, resolves `Jump` by name then id within the run's list, stops on `Stop`, errors after `10 × len` steps (decision 9). Used by `rustman-cli run` (`crates/rustman-cli/src/main.rs`) and the app runner (`src/app/update/runner.rs`).
- [x] TA1.5 Data-driven passes: a jump never crosses into the next iteration; each iteration restarts at the first request.

### 2. Database schema and migrations
- None.

### 3. Frontend integration
- [x] TA1.6 Runner list shows jumped-to rows (repeats appended as new rows; unvisited rows stay pending, not reordered), skipped rows greyed with "Skipped by script", a "Stopped by script" footer.
- [x] TA1.7 Single-tab send: `setNextRequest` is ignored with a console note "applies in the runner only" (Postman behaviour).
- [x] TA1.8 Script help and snippets (`crates/rustman-core/src/script_snippets.rs`) gain the three calls; `docs/scripting.html` updated.

Notes (landed in commit `4d70d5b`):
- Test scripts have the last word on `next`; a `skipRequest` in a test script is ignored.
- `Outcome.skipped` is serialized only when true, so `--json` output is unchanged for runs that skip nothing. A skipped request counts as passed and not as sent.
- App runner: a repeated request gets a new row (`RunnerMsg::Repeated`); "Run" relists first, so repeat rows from the last run go away. Rows are not reordered into execution order.
- Known side effect: the runner's delay between requests now also applies after the last request of a run.

Exit criteria:
- [x] A collection A,B,C where A sets next to C runs A,C; with `null` runs A only; a self-loop stops with the guard error.
- [x] `skipRequest` in pre-request sends nothing and reports skipped, in app and CLI.
- [x] Unit tests for `Plan`; JS tests for the three calls; tests of `rustman-core`, `rustman-js`, `rustman-cli` and the app pass, and `cargo test --no-default-features -p rustman -p rustman-cli` passes (485 + 19 tests). `cargo test --workspace` still shows the unrelated `rustman-git` failure in Known issues.

## Phase TA2: `pm.sendRequest`

Status: DONE · Blocks: none · Depends on: G1 · Est: 3 days

### 1. Backend architecture
- [x] TA2.1 Core port `ScriptFetch { fn fetch(&self, request: FetchRequest) -> Result<ScriptResponse, String> }`; `FetchRequest` from a URL string or `{url, method, header, body}` (Postman shapes: raw, urlencoded, formdata text).
- [x] TA2.2 `ScriptInput` and `ScriptChain` carry a `fetch: FetchHandle` (default: none, calls fail with "not available here"); `ScriptHost::run` is unchanged (decision 8).
- [x] TA2.3 `rustman-js`: native `__fetch` bound per run; `pm.sendRequest(req, cb)` calls it synchronously and invokes `cb(err, res)` with a response object that supports `.json()`, `.text()`, `.code`, `.status`, `.headers`, `.responseTime`; counter limits 20 calls (decision 8); counts against the 15 s deadline.
- [x] TA2.4 App fetch: `rustman-http::TransportFetch` blocks on its own runtime from the script thread, same client, TLS, proxy and cookie jar as normal sends; body capped by `SendOptions::body_limit`.
- [x] TA2.5 CLI wires the same `TransportFetch` (`Batch::fetch`); so does the app runner.
- [x] TA2.6 Sub-requests are listed in the parent's console as `→ GET url 200 (35 ms)`; not written to history.

### 2. Database schema and migrations
- None.

### 3. Frontend integration
- [x] TA2.7 Console view shows sub-requests; script help gets a `pm.sendRequest` token-refresh example.

Notes:
- Sub-requests are listed in the script's logs (shown in the console). A binary response body reaches the script as an empty string.
- Tests: `crates/rustman-js/tests/pm.rs` (`send_request`), `crates/rustman-http/tests/fetch.rs`, `crates/rustman-cli/tests/cli.rs` (token fetch end to end).

Exit criteria:
- [x] A pre-request script fetches a token from a local test server and the main request sends it (integration test with the one-shot server in `crates/rustman-http/tests/wire.rs` style).
- [x] The 21st call fails with a clear error; a fetch that would pass the deadline is cut off.
- [x] Without `js-scripts` everything compiles and tests pass.

## Phase TA3: JSON Schema and OpenAPI contract checks

Status: DONE · Blocks: MK4 · Depends on: G1, G2 · Est: 4 days

### 1. Backend architecture
- [x] TA3.1 Add `jsonschema` (default features off, decision 10) to `rustman-core`; G2.
- [x] TA3.2 `core::schema::validate(schema: &Value, instance: &Value) -> Vec<SchemaError { path, message }>`; local `$ref` and `$defs` only; remote ref is one error, never a fetch; never panics on any input (fuzz test seeded like `crates/rustman-core/tests/fuzz_template.rs`).
- [x] TA3.3 `pm.response.to.have.jsonSchema(schema)` and `tv4.validate`/`ajv`-compatible minimal shim: `pm.expect(...).to.have.jsonSchema`.
- [x] TA3.4 No-code check op `MatchesSchema` with the schema text as expected value (`crates/rustman-core/src/checks.rs`).
- [x] TA3.5 Contract link: a collection may reference an imported OpenAPI document (stored as text in a new `api_specs` table). `core::contract::check(spec, method, path, response)` finds the operation by path template, validates status is declared, `Content-Type` matches, body matches the schema (OpenAPI 3.0 schema converted to JSON Schema: `nullable`, `example`, `discriminator` ignored).
- [x] TA3.6 Contract results become test results named `contract: <reason>`, in app, runner and CLI (`--contract` flag defaults on when a spec is linked).

### 2. Database schema and migrations
- [x] TA3.7 Migration 9 `api_specs`: `id TEXT PK, collection_id TEXT REFERENCES collections(id) ON DELETE CASCADE, name TEXT, format TEXT CHECK(format IN ('openapi3','swagger2')), source TEXT NOT NULL, imported_at INTEGER`; index on `collection_id`.
- [x] TA3.8 Git store writes `specs/<id>.yaml|json` beside the collection file; same id validation as collections.

### 3. Frontend integration
- [x] TA3.9 Collection menu "API spec…": attach (file picker), replace, detach. One spec per collection; attaching replaces.
- [x] TA3.11 OpenAPI import offers "keep spec for contract checks" (default on). The spec travels with the import and is attached once the clash of ids is settled, to the collection that was added or replaced; Skip drops it.
- [x] TA3.10 Tests view groups contract failures with the JSON pointer of the failing field.

Exit criteria:
- [x] Schema validation fuzz test passes; draft 2020-12 test suite subset passes (`crates/rustman-core/tests/schema_suite.rs`, 51 cases written in the official suite's shape, not the official files).
- [x] A response missing a required field fails the contract check in app, runner and CLI.
- [x] Remote `$ref` gives an error, no network call (`a_remote_ref_is_one_error_and_nothing_connects`: a bound loopback listener never sees a connection).
- [x] G2 met for `jsonschema`.

## Phase TA4: Snapshot baselines and regression diff

Status: DONE · Blocks: none · Depends on: G1, G3 · Est: 3 days

### 1. Backend architecture
- [x] TA4.1 `core::baseline`: `Snapshot { request_id, status, headers: kept subset, body_normalized, content_type }`; normalization: JSON pretty with sorted keys, values at ignore JSONPaths replaced by `"<ignored>"` (reuse `crates/rustman-core/src/json_path.rs`).
- [x] TA4.2 `Collection.baseline_rules { ignore_paths: Vec<String>, ignore_headers: Vec<String>, compare_headers: bool }` (`skip_serializing_if` default, G3).
- [x] TA4.3 `compare(snapshot, response, rules) -> BaselineResult { status_changed, header_diffs, body_diff }` reusing `crates/rustman-core/src/diff.rs`; a mismatch is a failed test `baseline`.
- [x] TA4.4 CLI: `--baseline record|check` (record overwrites; check fails on mismatch); `--baseline-env` keys baselines by environment.

### 2. Database schema and migrations
- [x] TA4.5 Migration 10 `baselines`: `request_id TEXT, env_id TEXT NOT NULL DEFAULT '', recorded_at INTEGER, snapshot_json TEXT, PRIMARY KEY(request_id, env_id)`, FK to requests ON DELETE CASCADE. Never in git (decision 11).

### 3. Frontend integration
- [x] TA4.6 Runner toolbar: "Record baseline" / "Compare with baseline"; row badge `=` or `≠`; detail pane shows the diff with the existing diff view (`src/ui/response/diff.rs`); "Accept new" per row updates the baseline.
- [x] TA4.7 Ignore paths and headers editor, plus a compare-headers switch. It sits in the runner, under the options, while a baseline mode is on, not in a separate collection settings dialog; edits save to the collection at once.

Exit criteria:
- [x] Record then check with an unchanged server passes; a changed field fails; an ignored field changing passes (`core::baseline` tests, `batch` test, `cli` tests, app runner test).
- [x] Golden fixture for a collection with `baseline_rules` reviewed (G3): the testkit collection carries rules, so `native_export`, `native_export_all`, `git_working_tree/col-storefront`, `db_rows` and `db_schema` changed; old `db_rows` and `db_schema` kept as `legacy/*_2026_12_ta4.json`.

## Phase TA5: Reports

Status: DONE · Blocks: PF4, FL3 · Depends on: G1 · Est: 2 days

### 1. Backend architecture
- [x] TA5.1 `rustman-formats::report`: `junit(outcomes) -> String` (one `testsuite` per collection, `testcase` per request, failures per test name, `system-out` with URL and status), `html(outcomes) -> String` self-contained (inline CSS, no outside host, escapes every value), JSON reuses `batch::Report`.
- [x] TA5.2 CLI `--reporter table|json|junit|html` (repeatable) and `--out <FILE>` per reporter (`--reporter junit --out results.xml`); table stays on stdout.
- [x] TA5.3 Secrets in reports: a report holds no headers or bodies, so none can leak; secret-looking query values (`token`, `api_key`, `password`, ...) are masked in URLs.

### 2. Database schema and migrations
- None.

### 3. Frontend integration
- [x] TA5.4 Runner "Export report" menu: JUnit, HTML, JSON via save dialog.
- [x] TA5.5 `docs/github-action.md` example using `--reporter junit`.

Exit criteria:
- [x] JUnit matches a reviewed fixture (`crates/rustman-formats/tests/fixtures/junit.xml`) and a structure test allows only the standard elements; no XSD validator was run. HTML and JUnit escape a `<script>` in a request name.
- [x] Offline guard passes (no CDN in HTML): a test finds no `<script`, `<link` or `http://` in the page.

## Phase TA6: Runner robustness

Status: DONE · Blocks: none · Depends on: G1, G3 · Est: 3 days

### 1. Backend architecture
- [x] TA6.1 `SavedRequest.retry: Option<Retry { count: u8 (max 10), delay_ms, backoff: Fixed|Exponential, on: { network, status_5xx, status_429 } }>`; honours `Retry-After` up to 60 s; scripts run once per final attempt.
- [x] TA6.2 Run results persisted: `runs` and `run_items` tables; keep last 50 runs per collection.
- [x] TA6.3 "Rerun failed": builds a run from the failed items of a stored run, same environment and data row.

### 2. Database schema and migrations
- [x] TA6.4 Migration 11 `runs(id TEXT PK, collection_id TEXT, env_id TEXT, started_at INTEGER, finished_at INTEGER, summary_json TEXT)`, `run_items(run_id TEXT REFERENCES runs ON DELETE CASCADE, seq INTEGER, request_id TEXT, iteration INTEGER, outcome_json TEXT, PRIMARY KEY(run_id, seq))`, index `runs(collection_id, started_at DESC)`; trim to 50 in the same savepoint.

### 3. Frontend integration
- [x] TA6.5 Request Settings: Retry section. Runner: "Past runs" list, open one, "Rerun failed", attempts shown per row (`2/3`).

Notes:
- Retries live in the transport (`ReqwestTransport::send` loops over `Retry::next_wait`), so Send, the runner and `rustman-cli run` all retry and scripts see only the last attempt. Only connection failures (`SendError::Transport`, `ReadBody`) count as "network"; a malformed request is never retried. `Retry-After` is read in its seconds form only; an HTTP date falls back to the setting's delay.
- `pm.sendRequest` and OAuth token calls never retry.
- A run is kept when it finishes or is stopped, with the items in the order they ran. Run items name their request without a foreign key, so deleting a request keeps the record; deleting the collection deletes its runs. A stored item with an unreadable outcome makes the whole run unreadable, so a rerun never silently misses a failure.
- A rerun of a saved run restores its environment (when it still exists) and the data rows its items used, kept in `summary_json`, so it works even when the data file is gone.
- The CLI keeps no runs: its runs are not saved in the app's database.

Exit criteria:
- [x] Wire test: 503, 503, 200 with retry 3 passes in 3 attempts; `Retry-After: 1` waits 1 s (`crates/rustman-http/tests/retry.rs`).
- [x] Past runs survive a restart; trimming keeps 50 (`crates/rustman-store/src/runs.rs` tests).
- [x] Goldens with `retry` reviewed (G3): `saved_request_variants` gains `req-retry`, `db_schema` gains `runs` and `run_items`; old copies kept as `legacy/*_2026_12_ta6.json`.

---

## Phase PF1: Timing waterfall

Status: DONE · Blocks: PF2 · Depends on: G1 · Est: 3 days

### 1. Backend architecture
- [x] PF1.1 `domain::response::Timings { dns_us, connect_us: Option<u64>, ttfb_us, download_us: u64 }` on `run::Response` and `HttpResponse` (`#[serde(default, skip_serializing_if)]`). Microseconds, so loopback requests do not all read 0 ms.
- [x] PF1.2 `rustman-http::timing`: a `TimedResolver` (`ClientBuilder::dns_resolver`) and a `TimedConnect` layer (`connector_layer`) record what each opened connection cost, kept per host and claimed by the next request to that host (decision 12, revised below).
- [x] PF1.3 TTFB = send start to response headers; download = headers to last body byte, both of the last hop. DNS and connect are summed over redirect hops.

### 2. Database schema and migrations
- None (history keeps `duration_ms`; timings are not persisted).

### 3. Frontend integration
- [x] PF1.4 Time in the response header has a tooltip: one line per phase with a bar, "Connection reused" when none was opened. A tooltip, not a popover: the header already uses tooltips for size and redirects.
- [x] PF1.5 `pm.response.timings` in scripts: `{dns, connect, ttfb, download}` in ms, `null` for a phase a reused connection skipped.

Notes:
- reqwest's connector layer wraps TCP connect and the TLS handshake as one step and does not expose them apart, so `connect_us` is TCP plus TLS for `https`. There is no separate `tls_us`. Decision 12 is revised and the TLS exit criterion reworded.
- The layer's request type is not nameable outside reqwest; the host is read from its `Debug` text (`timing::host_of`, unit tested). A reqwest upgrade that changes that text makes timings silently absent, not wrong.
- A request through a proxy connects to the proxy host, so it reports no connect time.
- Concurrent requests to one host share the ledger: the first to finish claims the connection setups, the others report reused.

Exit criteria:
- [x] Wire test: first request has dns and connect timings, second on the same connection reports reused (`crates/rustman-http/tests/timing.rs`).
- [x] Connect timing covers the TLS handshake for `https` (not measurable apart; see notes). Not tested against a rustls server.

## Phase PF2: Load engine

Status: DONE · Blocks: PF3, PF4 · Depends on: PF1 · Est: 5 days

### 1. Backend architecture
- [x] PF2.1 `core::load`: `LoadPlan { collection, groups, requests, profile, think_time, scripts, env, thresholds }`; `Profile::Constant { vus, duration_ms } | Ramp { stages } | Rate { rps, duration_ms, max_vus }` with `target_vus(elapsed)` and `validate()`.
- [x] PF2.2 Executor in the new crate `rustman-load` (decision 23), generic over `HttpTransport + Clone`, `Clock` and `ScriptHost`: one task per virtual user, each with its own `Batch` clone (variables and scripts stay per user); cancellation token; graceful stop that drains in-flight requests for up to 5 s. Rate profiles are open-model: arrivals on an interval, at most `max_vus` in flight, the rest counted as dropped iterations.
- [x] PF2.3 Metrics: `Histogram` with 128 exact buckets plus 64 sub-buckets per power of two (at most 0.8 % relative error, values clamped to 2^32 µs, no floats); `Recorder` keeps per-second series (requests, errors, p50/p90/p95/p99, bytes, users), per-request summaries, errors by kind (timeout, connect, TLS, other, status, check) and `dropped_iterations`; `LoadSummary` is serializable.
- [x] PF2.4 Thresholds: `Threshold::parse` for `p95<500ms`, `error_rate<1%`, `rps>100`, `checks>99%` (also min, avg, p50, p90, p99, max; `<`, `<=`, `>`, `>=`; ms, us, s units); evaluated at the end; a seeded random-input test checks it never panics.
- [x] PF2.5 Client tuning: `ClientOptions::pool_max_idle_per_host` (`Some(0)` opens a connection per request). The app and CLI keep the default; neither sets it from the users count yet.
- [x] PF2.6 Limits: at most 2 000 users, 1 hour and 50 ramp stages, refused with a reason before anything is sent. The protected-environment confirmation belongs to SV2 and is not built yet.

### 2. Database schema and migrations
- [x] PF2.7 Migration 12 `load_runs(id, collection_id REFERENCES collections ON DELETE CASCADE, started_at, plan_json, summary_json, series_json)`, index `(collection_id, started_at DESC)`; keeps the newest 20 per collection; `Change::PutLoadRun`, `Change::DeleteLoadRun`, `rustman_store::list_load_runs` (without series) and `get_load_run` (with series). `LoadPlan::setup()` gives the `LoadSetup` that is stored.

### 3. Frontend integration
- [x] PF2.8 Contract for PF3/PF4: `LoadEvent::{Tick(SecondStats), Done(LoadSummary), Failed(String)}` over a `tokio::sync::mpsc::UnboundedSender`; `rustman_load::run(plan, base_batch, runner, host, cancel, events) -> Result<LoadSummary, String>`.

Notes:
- The executor is not in `rustman-core` because core has no async runtime and does no I/O; core holds the model, metrics and thresholds, `rustman-load` holds the scheduling (decision 23).
- With scripts off, the engine blanks every script of the plan and still goes through `Batch::run_step`, so auth inheritance and variables behave exactly as in the runner.
- Latency is `dns + connect + ttfb + download` from PF1 timings when the transport reports them, else the request's `duration_ms`.
- Tests use tokio's paused clock and a fake transport: constant, ramp and rate profiles hit their expected request counts (constant 400, ramp 1 500 within 5 %, rate 500 within 1 %); a stopped run keeps a partial summary; a rate the users cannot keep up with drops iterations.

Exit criteria:
- [x] Deterministic tests with a fake transport and virtual clock: constant, ramp and rate profiles hit expected request counts within 1 % (the ramp within 5 %, since its users start on a 100 ms schedule step).
- [x] Histogram percentiles within 1 % on uniform and skewed distributions.
- [x] Threshold parser random-input test passes.

## Phase PF3: Load panel in the app

Status: IN REVIEW · Blocks: none · Depends on: PF2 · Est: 4 days

### 3. Frontend integration (app only)
- [x] PF3.1 Entry points: "Load test…" in the collection, folder and request context menus, and the command palette command "Load Test Current Request" (needs a saved request).
- [x] PF3.2 Config form: profile (constant users, ramp, constant arrival rate), users, duration, stages (`10:30s, 50:1m`), requests per second, most users, think time, run scripts, environment, thresholds. Bad fields are named in the status line and nothing starts (`LoadForm`).
- [x] PF3.3 Live view: iced `canvas` line charts (requests per second, p95 latency, errors) fed by one event per second over a stream; per-request table and thresholds once finished; Stop drains and keeps a partial summary. The engine runs on its own 4-thread runtime inside `spawn_blocking`, so the UI thread does none of its work.
- [x] PF3.4 Summary with pass/fail thresholds; past load runs (newest 20 per collection) opened from a picker; compare the open run with a saved one (requests, per second, failed, p50, p95, p99); export JSON and a self-contained HTML report (`rustman_formats::report::load_html`).
- [x] PF3.5 Load runs never write per-request history (the engine does not touch it; a reducer test reads the history table after a run).
- [x] PF3.6 Screen redesign after the user's feedback that it looked old and disabled: setup panel beside the results (stacked under 820 px), planned load drawn before a run, verdict and thresholds with units first, charts that keep their scale through one spike and read out the second under the pointer, past runs as a list with Open and Compare. `src/ui/load/{setup,results,past_runs,chart}/`.

Notes:
- `rustman-core::load::{parse_duration, parse_stages}` are shared with `rustman-cli load` (PF4).
- The HTML report has two inline SVG sparklines instead of canvas charts; it holds no script, no link and no outside URL (test).
- `iced` gains its `canvas` feature (already enabled through the vendored editor, so no new crate).
- The palette entry is for the current request only: palette commands carry no context, so a collection or folder is opened from the sidebar.
- "Compare" shows the saved run's value under each figure of the open run; a side-by-side chart overlay is not built.

Exit criteria:
- [ ] 100 VUs for 30 s against a local server keeps the UI responsive (frame time under 32 ms during run). Not measured: it needs the running app. The engine is off the UI thread and the view only redraws three small canvases once a second; confirm by hand (smoke checklist).
- [x] Stop drains and shows a partial summary (`stopping_drains_what_is_in_flight_and_keeps_a_partial_summary`, engine; the app shows `Stopped early`).

## Phase PF4: `rustman-cli load`

Status: DONE · Blocks: none · Depends on: PF2, TA5 · Est: 2 days

- [x] PF4.1 `rustman-cli load <SOURCE> [--request NAME] (--vus N [--duration 30s] | --stages 10:30s,50:1m | --rps N [--duration 1m] [--max-vus N]) [--think 200ms] [--threshold EXPR]... [--reporter json|junit|html --out FILE]`; the `run` options for environment, variables, TLS, proxy and scripts carry over. Exactly one of `--vus`, `--stages`, `--rps`; options that do not belong to the chosen profile are refused by name.
- [x] PF4.2 One line a second on stderr (rewritten in place on a TTY, plain lines otherwise), then a summary with a pass or FAIL line per threshold. Exit 0 when every threshold passed, 1 when one failed, 2 when nothing could run (bad flag, bad threshold, no such request). Ctrl-C stops early and still reports.
- [x] PF4.3 `--help` text and a "Load testing" section in `docs/github-action.md`.
- [x] PF4.4 `load_junit` in `rustman-formats` (one test case per threshold, a `failure` on a failed one); JSON and HTML reuse `load_html` and the summary.

Notes:
- A collection run from the CLI reads no history and writes none; a saved-in-app source is read only.
- The CLI runs the engine on its own 4-thread runtime, like the app.
- `--reporter junit` for a load run names thresholds, not requests: a failing request shows up through `error_rate`.

Exit criteria:
- [x] Integration tests (`a_load_run_exits_0_when_every_threshold_passes_and_1_when_one_fails`, `a_load_junit_report_has_one_case_per_threshold_and_marks_the_failed_one`, `a_load_run_that_cannot_start_exits_2_and_says_why`) pass against a local server.

---

## Phase SV1: Secrets encrypted at rest

Status: DONE · Blocks: CP2, SV3 · Depends on: G1, G2, G3, G4 · Est: 5 days

### 1. Backend architecture
- [x] SV1.1 New module `rustman-store::vault`: `Vault::open(service = "rustman", account = <data-dir hash>)` reads or creates a 32-byte key in the OS keyring (`keyring` with `windows-native`, `apple-native`, `linux-native-sync-persistent` features); `seal(&str) -> String` as `enc:v1:<base64(nonce24 || ciphertext)>`, `open(&str) -> Result<String, VaultError>`; plain values pass through `open` unchanged.
- [x] SV1.2 Sealing happens at the store boundary: every write of a field that `rustman_core::secrets` classifies (request auth secrets, credential headers, OAuth tokens and client secrets, secret-kind environment and collection variables, client-cert key passphrase) is sealed; every read opens. Core stays I/O-free.
- [x] SV1.3 Git store keeps stripping secrets as today; ciphertext never reaches git files or exports.
- [x] SV1.4 Keyring unavailable: decision 14 (plaintext + warning, or refuse with "Require vault").
- [x] SV1.5 Recovery: Settings "Export recovery key" (shown once, base64) and "Import recovery key" for a new machine or a wiped keyring.
- [x] SV1.6 `rustman-cli` opens the same vault; `--no-vault` fails clearly if values are sealed.

### 2. Database schema and migrations
- [x] SV1.7 Migration 14 (13 is FL1 `flows`) `vault_meta(key TEXT PK, value TEXT)` holding `key_check` (sealed known text) and `sealed_at`. A one-time Rust step after the SQL migration seals existing secrets inside one savepoint, after copying the DB to `rustman.db.pre-vault` (decision 15); the copy is deleted after the next clean start.
- [x] SV1.8 Wrong key (check fails): open read-only and show "Vault key does not match this data; import the recovery key".

### 3. Frontend integration
- [x] SV1.9 Settings > Security: vault status (OS keyring name, sealed count), export/import recovery key, "Require vault".

Notes:
- `rustman-store::vault` names the read side `unseal`, not `open`, to keep it apart from opening a database. Sealing happens in the store modules through `Sealer`, which looks up the vault bound to the connection's database file (decision 25).
- `rustman_core::secrets` gained `request_credentials`, `auth_credentials`, `variable_credentials` and `credential_values`; `strip_*` use them, so stripping and sealing cover the same fields. The session's `TabSnapshot::credentials` uses `credential_values` too.
- There is no client-certificate passphrase in the model (Settings, Network holds file paths only), so SV1.2 has nothing to seal there.
- After the migration's savepoint commits, the WAL is checkpointed and the file vacuumed, so plaintext pages do not survive in `rustman.db` or its WAL (test reads both files).
- Unopenable sealed values read as empty strings, so ciphertext is never sent.
- Recovery import takes effect at the next start ("Restart Rustman to unlock your data").
- Not checked by hand yet: the real OS keyrings (tests use an in-memory key store; the CLI tests only read the Windows Credential Manager) and the Linux build with vendored libdbus. See the smoke checklist.

Exit criteria:
- [x] A secret written in the app is ciphertext in `rustman.db` (test reads the raw row): `a_secret_written_after_unlock_is_ciphertext_in_the_file`, `an_open_tab_s_token_is_sealed_in_the_session_and_restored`.
- [x] A pre-vault database migrates and every secret still sends correctly; the backup exists until the next clean start: `the_first_unlock_seals_every_secret_and_keeps_a_backup`, `the_next_start_unlocks_with_the_stored_key_and_drops_the_backup` (secrets read back from the store; the send path reads the same domain values).
- [x] Wrong key opens read-only; recovery key import restores: `a_wrong_or_missing_key_locks_and_the_recovery_key_restores`, `a_wrong_key_opens_read_only_and_says_how_to_recover`, CLI `encrypted_saved_data_needs_its_key`.
- [x] G4 security review written (`docs/SECURITY_AUDIT.md`, "Review: secrets at rest with the OS keyring"); G3 goldens unchanged except the additive `vault_meta` table in `db_schema.json` (legacy copy `db_schema_2026_12_sv1.json`); no export golden changed.

## Phase SV2: Protected environments

Status: DONE · Blocks: none · Depends on: G1 · Est: 2 days

- [x] SV2.1 `AppEnvironment.protected: bool` and `color: Option<String>` (new columns via migration 15, since SV1 took 14: `ALTER TABLE environments ADD COLUMN protected INTEGER NOT NULL DEFAULT 0, ADD color TEXT`).
- [x] SV2.2 Send with a protected environment: confirm dialog for methods other than GET/HEAD/OPTIONS ("Send POST to production?") with "Don't ask for 10 minutes".
- [x] SV2.3 Runner, load, flows: refuse unless "I understand this targets <env>" is ticked; CLI needs `--allow-protected`.
- [x] SV2.4 UI: coloured top band and environment chip in the protected colour.

Notes:
- "Send in two environments" (PE3) is gated as well: it sends the same request, so it would have been a way around SV2.2. It asks only for methods that can change data.
- A pre-request script can change the method after the first check, so `finish_pre_request` checks again. Confirming then runs the pre-request scripts a second time.
- Not asked about: `pm.sendRequest` calls made by a script, OAuth token requests and WebSocket connections.
- Flows have no entry point yet. FL2.4 (run in the app) and FL3.1 (`rustman-cli flow`) must apply the same tick and `--allow-protected`; `state::protection::is_unacknowledged` and `source::load` are there for it.
- The snooze is per environment, lasts 10 minutes, is kept in memory only, and can be ended from the band ("Ask again").
- Protection is a local setting: Postman environment exports do not carry it.

Exit criteria:
- [x] Each entry point blocks without confirmation (reducer tests); CLI exits 2 without the flag: `a_post_waits_for_the_answer_and_a_cancel_sends_nothing`, `a_script_that_turns_a_get_into_a_post_is_stopped_until_confirmed`, `comparing_a_post_with_a_protected_environment_needs_the_tick`, `a_protected_environment_blocks_a_run_until_it_is_acknowledged`, `a_protected_environment_blocks_a_load_test_until_it_is_acknowledged`, CLI `a_protected_environment_needs_the_flag_for_runs_and_load_tests`. Flows have no entry point yet (see Notes).

## Phase SV3: Secret hygiene

Status: DONE · Blocks: none · Depends on: SV1 · Est: 3 days

- [x] SV3.1 History: setting "Mask secrets in history" (default on) stores credential headers and auth values masked.
- [x] SV3.2 Leak warnings at send: a secret-kind variable's value in the URL query, or a request carrying an environment's secret to a host outside that environment's optional `allowed_hosts` list; warning in the response pane with "Send anyway".
- [x] SV3.3 Console and script logs mask known secret values (exact match replace).
- [x] SV3.4 Exports (`ExportOptions.include_secrets = false` default) already strip; add a final scan that refuses an export containing a known secret value unless confirmed.

Notes:
- Detection and masking live in `rustman-core::leaks` (`KnownSecrets`, `find_leaks`, `is_allowed_host`), history masking in `rustman-core::history_mask`.
- Migration 16 adds `environments.allowed_hosts` as text (hosts separated by commas or spaces, `*.example.com` and ports allowed; empty allows any host).
- A history entry remembers the saved request it came from (`history_source` inside `request_json`). Opening it restores masked credentials from that request, inherited auth included; one without a match is blanked, never sent as a mask. Entries recorded before SV3 are left as they were and age out at 100.
- "Send anyway" covers later sends of the same tab while the warnings stay the same. It runs the pre-request scripts again.
- Values shorter than 4 characters are not masked or searched for, since they match ordinary text.
- Not checked for leaks: `pm.sendRequest`, OAuth token requests, WebSocket connections, redirects, the runner, load tests and `rustman-cli`. Test names and assertion messages are not masked.

Exit criteria:
- [x] Tests for each warning; masked history entries still re-send correctly from the live request (values restored from the collection, not history): `a_secret_in_the_query_waits_for_an_answer_and_is_asked_about_once`, `a_secret_goes_to_another_host_only_after_send_anyway`, `a_masked_history_entry_sends_with_the_saved_request_s_credentials`, `logs_and_errors_mask_secrets_from_every_scope`, `an_export_that_still_holds_a_secret_waits_for_confirmation`.

---

## Phase MK1: `rustman-serve` and the mock engine

Status: DONE · Blocks: MK2-MK4, CP1 · Depends on: G1, G2 · Est: 5 days

### 1. Backend architecture
- [x] MK1.1 New crate `crates/rustman-serve` (depends on core; `hyper` with `server`,`http1`,`http2`; `hyper-util`; tokio `net`): `Listener::bind(127.0.0.1:port)` (port 0 picks one), graceful shutdown via `CancellationToken`, request log channel `ServeEvent`.
- [x] MK1.2 Route table from a collection: method + path template (`{{var}}`, `:param`, `{param}` become segment wildcards), optional query/header matchers taken from enabled params/headers marked "match"; precedence: most literal segments wins, then declared order.
- [x] MK1.3 Response choice per route: saved examples; header `x-mock-response-name` or `x-mock-response-code` picks one (Postman compatible); otherwise the first 2xx example, then the first.
- [x] MK1.4 Per-mock options: base path, latency fixed or range, CORS (allow all, preflight answered), unmatched → 404 JSON listing nearest routes.
- [x] MK1.5 Limits: 10 MiB request body read, 1 000 concurrent connections, never panics on malformed input (fuzz route matcher).
- [x] MK1.6 Bind address is fixed to `127.0.0.1` in code (G5); a test asserts it.

### 2. Database schema and migrations
- [x] MK1.7 Migration 17 `mocks(id TEXT PK, collection_id TEXT UNIQUE REFERENCES collections ON DELETE CASCADE, port INTEGER, options_json TEXT, auto_start INTEGER DEFAULT 0)`.

### 3. Frontend integration
- [x] MK1.8 Contract: `ServeEvent::{Started{port}, Hit{method, path, matched: Option<(request_id, example_id)>, status, ms}, Stopped, Failed(String)}`.

Notes:
- A path segment can mix text and a variable (`report-{{day}}.csv`). Order of preference: most literal segments, then most partly literal ones, then most marked params and headers, then declared order. `HEAD` falls back to the `GET` route.
- An example asked for by header that does not exist is a 404 listing the examples; a matched request without examples is a 501.
- CORS is on by default and answers `*` without credentials, so a page that sends cookies to the mock is refused by the browser.
- `MockServer::replace` swaps the collection while it runs. Hits are dropped, not waited for, when the event channel is full.
- HTTP/2 without TLS is accepted (hyper-util `auto`) but has no test of its own.

Exit criteria:
- [x] Integration tests over loopback: match by method/path, example selection headers, CORS preflight, 404 suggestions.
- [x] Route matcher fuzz test; G2: `cargo deny check bans licenses sources` ok; `advisories` still fails on the known `serde_json` entries.

## Phase MK2: Dynamic responses

Status: DONE · Blocks: none · Depends on: MK1 · Est: 2 days

- [x] MK2.1 Example bodies and headers are templates: `{{$guid}}` and other dynamic variables (`crates/rustman-core/src/dynamic.rs`), `{{request.path.<name>}}`, `{{request.query.<name>}}`, `{{request.header.<name>}}`, `{{request.body.<jsonpath>}}`.
- [x] MK2.2 Example field `mock.when` (`SavedExample.mock`, written only when set): optional body JSONPath equals value, so different bodies pick different examples.
- [x] MK2.3 Optional status override per example; template errors return 500 with the reason.

Notes:
- In a JSON body a value inside quotes is escaped and one outside is written as a JSON value, so `{"id": {{request.path.id}}}` answers `{"id": 7}`. A part the call does not have is empty text, or `null` outside quotes in JSON. Placeholders that are neither `$dynamic` nor `request.…` are left as written.
- `request.body.<JSONPath>` takes the first value found; `$.` may be left out.
- Examples with a condition are tried first, in order; the unconditional ones answer the rest. When every example has a condition and none holds, the answer is a 501.
- The condition and the status override are edited in the app in MK3.

Exit criteria:
- [x] Tests: path param echoed, body field echoed, `$guid` differs per hit.

## Phase MK3: Mocks panel and CLI

Status: DONE · Blocks: none · Depends on: MK1 · Est: 3 days

- [x] MK3.1 Sidebar section "Mocks": per collection start/stop, port, copy base URL, auto-start.
- [x] MK3.2 Live hit log; click opens the matched request; unmatched hit offers "Create request + example".
- [x] MK3.3 "Mock base URL" environment helper: creates or updates a variable `mockUrl` in the chosen environment.
- [x] MK3.4 `rustman-cli mock <SOURCE> [--port N]`, runs until Ctrl+C, logs hits.

Notes:
- The panel is `src/ui/sidebar/mocks/`, its state `src/state/mocks.rs`, its reducer `src/app/update/mocks.rs`. A running mock is given the collection again after every write that can change its answers.
- A call that matches a request without a fitting example counts as matched, so only a call nothing matches offers "Create request and example".
- Examples get their body condition and mock status, and params and headers their "required" mark, in the request's Examples tab.
- Without a port the mock takes a free one at each start, so `{{mockUrl}}` has to be saved again; a fixed port avoids that.
- `rustman-cli mock` also takes `--base-path`, `--latency` and `--no-cors`, and starts from the settings saved in the app. Ctrl-C itself is not covered by a test; the test ends the process.
- Not checked by hand in the running app yet.

Exit criteria:
- [x] Start, hit, stop from the app; port in use gives a clear error; CLI integration test.

## Phase MK4: Mock from OpenAPI

Status: DONE · Blocks: none · Depends on: MK1, TA3 · Est: 3 days

- [x] MK4.1 Routes from a linked spec (TA3); responses from `example`/`examples`, else generated from the schema (types, formats, enums, `minItems`, depth limit 8).
- [x] MK4.2 Optional request validation against the spec: invalid request → 400 with schema errors.

Notes:
- Code: `crates/rustman-core/src/contract/generate.rs` (bodies from schemas) and `serve.rs` (answers and request checks). Saved examples win; the spec answers the rest, and `x-mock-response-code` picks one of its responses.
- A body made with the schema's own `example` values is checked against the schema, and made again without them when they do not fit. A schema with a `pattern` gets text that may not match it.
- At most 5 000 values and 100 items per list, so no spec can ask for an endless body. The same schema always gives the same body.
- Not checked in requests: object parameters, cookies, form bodies.
- `tests/fuzz_mock.rs` leaves out `multipleOf` of zero or less: `jsonschema` 0.64 overflows on it in debug builds (`jsonschema-value` `numeric.rs`, `binary_parts`). Release builds do not check overflow and go on with a wrong verdict for such an invalid schema.

Exit criteria:
- [x] Petstore fixture served; generated bodies validate against their schemas.

---

## Phase CP1: Forward proxy

Status: DONE · Blocks: CP2, CP3 · Depends on: MK1 · Est: 4 days

- [x] CP1.1 `rustman-serve::proxy`: HTTP/1.1 forward proxy on `127.0.0.1`; absolute-form requests forwarded through a reqwest client (no proxy loop: the proxy's own client never uses itself as proxy); hop-by-hop headers removed.
- [x] CP1.2 `CONNECT` tunnelled as raw bytes; capture records host, port, bytes, duration only.
- [x] CP1.3 Captured exchange: `Capture { id, started_at, method, url, request_headers, request_body (cap 1 MiB), status, response_headers, response_body (cap 5 MiB), timings, tunnel: bool }` into a bounded in-memory buffer (decision 17).
- [x] CP1.4 Host include/exclude filters at capture time.

Notes:
- Code: `crates/rustman-core/src/capture.rs` (`Capture`, `CaptureBuffer`, `HostFilter`), `crates/rustman-serve/src/proxy/`, `rustman_http::try_build_forwarding_client`. Nothing in the app starts the proxy yet: that is CP3.
- An exchange is reported twice with one id, when it starts and when it ends, so the table can show it while it runs. A response that breaks off, or a client that leaves, is reported with the reason.
- Bodies are streamed through and kept as sent, still encoded, up to the caps; the size counted is the full one.
- The proxy's client ignores `HTTP_PROXY` and its kin, follows no redirects and adds no cookies or `User-Agent`. A company proxy has to be given explicitly in `ClientOptions`; tunnels connect directly and do not use it.
- Calls to the proxy's own address are refused. Plain WebSocket upgrades (`ws://`) are not passed on, since `Upgrade` is a hop-by-hop header.

Exit criteria:
- [x] Integration test: client → proxy → local server captured with bodies; CONNECT tunnel works for a TLS test server.

## Phase CP2: HTTPS interception

Status: DONE · Blocks: CP4 · Depends on: CP1, SV1, G4 · Est: 5 days

- [x] CP2.1 Root CA generated with `rcgen` on first enable (10-year, name "Rustman Local Proxy CA <data-dir hash>"), key sealed with the vault (decision 16).
- [x] CP2.2 Per-host leaf certificates cached in memory (LRU 500), served with `tokio-rustls`; upstream connection verifies the real server with the app's TLS options.
- [x] CP2.3 Interception off by default and per host list ("intercept only these hosts"); hosts that fail the handshake (pinned clients) fall back to tunnel and are flagged.
- [x] CP2.4 Settings: "Export CA certificate (PEM)", install instructions per OS in docs; "Regenerate CA" revokes the old one.

Notes:
- Code: `crates/rustman-serve/src/proxy/{ca,intercept}.rs`, `crates/rustman-store/src/proxy_ca.rs` (migration 18, table `proxy_ca`), `src/app/update/capture_ca.rs`, Settings > Security. Guide for users: `docs/https-capture.md`.
- Stricter than decision 14: without a vault there is no authority at all, since a key a system trusts must not be on disk in plaintext.
- The authority is made at the first export, not when interception is switched on, because a client has to trust the certificate before capture is of use.
- "Regenerate CA" is **Replace certificate**. Nothing can revoke a certificate in the systems that trust it, so the page gives the old fingerprint to remove.
- Clients may speak HTTP/1.1 or HTTP/2 inside the tunnel. WebSocket upgrades do not work through an intercepted host.
- A connection the client closes before its TLS hello does not flag the host: browsers open connections they never use.
- Choosing the hosts in the app is part of the capture view (CP3).

Exit criteria:
- [x] Test client trusting the exported CA sees decrypted capture; client not trusting it fails the handshake and the host is flagged.
- [x] G4 review of CA handling written.

## Phase CP3: Capture inspector

Status: DONE · Blocks: CP4 · Depends on: CP1, PE4 · Est: 4 days

- [x] CP3.1 New main view "Capture": start/stop, port, live table (method, host, path, status, type, size, time), filters, search.
- [x] CP3.2 Detail pane reusing request/response views (`src/ui/response/*`).
- [x] CP3.3 Actions: Replay, Open in tab (editable), Save to collection, Save as example, Export selection as HAR, Clear.
- [x] CP3.4 "Copy proxy settings" button: `HTTP_PROXY` lines for shells.

Notes:
- Code: `src/ui/capture/`, `src/app/update/capture/`, `src/state/capture.rs`, `crates/rustman-core/src/capture/search.rs`, `crates/rustman-http/src/capture.rs` (decodes the bodies, which are recorded as sent). It opens from the icon rail or **Show Capture** in the palette and takes the place of the open request.
- The detail pane shares the header and body views of the response pane's Request tab. A long body shows its first 32 KB there; **Open in tab** shows the whole answer in the normal response pane, next to the editable request.
- Replay opens the call in a tab and presses Send, so protected environments and network settings apply, and the new answer can be compared with the captured one. A request whose body was cut off is not replayed.
- **Save as example** offers the saved requests that make the same call, using the mock router; up to three leading path segments may belong to the base URL.
- Port and host lists are kept in the session; captures never are. HAR export masks credentials unless told otherwise.
- Measured with 5 000 captures in a debug build: a search takes 9 ms; laying out a frame takes 1.4 ms, or about 17 ms when every row in it is new. New rows arrive in batches every 50 ms.
- `src/test_window.rs` draws the window in software with its widget state, for tests of scrolling; with `RM_BENCH_SHOTS` set it saves screenshots.

Exit criteria:
- [x] 5 000 captures keep the table smooth (virtualized list); buffer trims at the cap.

## Phase CP4: Breakpoints and rewrite rules

Status: DONE · Blocks: none · Depends on: CP3 · Est: 4 days

- [x] CP4.1 Rules: match (host, path glob, method) → action: breakpoint on request/response, map remote (rewrite host/path), map local (answer from a file or a mock route), set/remove header, delay.
- [x] CP4.2 Breakpoint pauses the exchange, the app shows an editor, "Continue"/"Abort"; paused exchanges time out after 60 s and continue unchanged.
- [x] CP4.3 Rules stored in a `proxy_rules` table (migration 19, `id, position, enabled, rule_json`).

Notes:
- Code: `crates/rustman-core/src/capture/{rules,paused}.rs` (what the rules do to a call, no I/O), `crates/rustman-serve/src/proxy/{exchange,hold,local,resumed}.rs`, `crates/rustman-store/src/proxy_rules.rs`, `src/app/update/capture/rules.rs`, `src/ui/capture/{rules,paused}/`.
- Rules apply in their order. The first one that maps the call decides where its answer comes from; header changes and delays of all matching rules add up, delays to 60 s at most. They apply to HTTP calls and to HTTPS calls on decrypted hosts, recorded or not.
- A capture keeps the request as the program sent it and the response as the program got it; a note in the detail says what was changed.
- To make a paused response editable, the proxy asks the server for an uncompressed body when a response breakpoint matches. Bodies over 10 MB, and responses that don't end within 60 s (event streams), are passed on without pausing. The editor takes text up to 256 KB; other bodies go on as they are while the rest can be edited.
- An answer from a mock uses the collection's examples and API spec as they are now; the mock server needn't be running.
- A credential in a header rule is sealed by the vault like other secrets (`crates/rustman-store/tests/vault.rs`).

Exit criteria:
- [x] Tests for each action; a breakpoint left alone continues after 60 s.

---

## Phase FL1: Flow model, storage and engine

Status: DONE · Blocks: FL2, FL3 · Depends on: TA1, G3 · Est: 5 days

### 1. Backend architecture
- [x] FL1.1 `core::flow`: `Flow { id, collection_id, name, nodes: Vec<Node>, edges: Vec<Edge>, entry: NodeId }`; `NodeKind::{Request(request_id), Condition(Check), Delay(ms), SetVariables(Vec<(scope, name, template)>), ForEach { source: JSONPath over a variable, item_var }, Script(source), Stop}`; ports: `ok`/`fail` (request), `true`/`false` (condition), `each`/`done` (for-each).
- [x] FL1.2 Validation: one entry, edges reference existing ports, unreachable nodes warned, cycles allowed only through a for-each or with a step cap.
- [x] FL1.3 Engine over `Batch::run_step` (shared variables, scripts, auth); request nodes run their extractors (`checks::Extractor`); `fail` = no response, status ≥ 400 or a failed test; step cap 10 000; `FlowEvent::{NodeStarted, NodeFinished(outcome), Done}`.

### 2. Database schema and migrations
- [x] FL1.4 Migration 13 (the number is the next free one; the 17 in the first draft assumed SV, MK and CP landed first) `flows(id TEXT PK, collection_id TEXT REFERENCES collections ON DELETE CASCADE, name TEXT, flow_json TEXT, sort_order INTEGER)`.
- [x] FL1.5 Git store: `flows/<id>.json` per flow, id validated like collection ids; golden fixture `flow.json` (G3). Native export of flows and the Postman warning (decision 18) need the import path to remap request ids, so they move to FL2 with the editor, where the import and export UI is touched anyway.

### 3. Frontend integration
- [x] FL1.6 Contract for FL2: `Change::PutFlow(Box<Flow>)` and `Change::DeleteFlow { id }` are the CRUD writes; `AppState.flows` holds every flow and is cleared per collection on delete; `flow::run` takes an `on_event` callback that receives `FlowEvent::{NodeStarted, NodeFinished(NodeResult), Finished(FlowSummary)}`, so FL2 keeps the last `NodeResult` per node id for the canvas; `flow::validate` gives `Problem { severity, node, message }` for the editor.

Exit criteria:
- [x] Engine tests: branch on status, for-each over a JSON array of 3 ids, stop node, step cap error (`crates/rustman-core/src/flow/tests.rs`, 11 tests).
- [x] Golden fixture reviewed; git round trip keeps flows (`flow.json`, `db_schema.json` gains only `flows`, legacy copy `db_schema_2026_12_fl1.json`; `crates/rustman-git/tests/vcs.rs`).

## Phase FL2: Flow editor

Status: DONE · Blocks: none · Depends on: FL1 · Est: 6 days

- [x] FL2.1 Sidebar: flows listed under their collection; new, rename, duplicate, delete with undo (`src/ui/sidebar/undo.rs`).
- [x] FL2.2 Canvas (iced `canvas`): pan/zoom, drag nodes, drag from port to port to connect, delete with Del, snap to grid; request nodes dragged from the tree.
- [x] FL2.3 Inspector for the selected node; validation problems listed and highlighted.
- [x] FL2.4 Run (with the protected-environment tick of SV2.3): nodes colour by state live; click a node to see its request/response; variables panel shows values after each step.
- [x] FL2.5 Keyboard reachable: Tab through nodes, arrows move, Enter opens inspector.
- [x] FL2.6 Moved here from FL1.5: native export and import carry flows with remapped request ids, and the Postman export says that flows are left out (decision 18).

How it landed:
- Core gained `flow/edit.rs` (every change of a flow, grid snapping, copying with new ids), and `flow::run` now reports the full response, console and changed variables of each step. Validation also refuses a set-variables node without a variable name.
- The editor takes the place of the open request, like the capture view: `src/state/flows.rs` (viewport, undo, run), `src/app/update/flows/`, `src/ui/flows/` (canvas, inspector, result, run panel, toolbar).
- A run keeps its last 300 steps and the first part of each body; the variables of older steps stay in the variables panel.
- `iced_tiny_skia` goes from 0.14.0 to 0.14.1: the older version clips canvases in the wrong place when the app draws without a GPU, which also hid parts of the load charts.

Exit criteria:
- [x] Build a login → list → for-each detail flow by hand and run it; reload keeps layout. Done with pointer events on the real widgets against a local server (`a_login_list_and_detail_flow_is_built_with_the_pointer_run_and_kept`), not in the running app: see the smoke checklist.

## Phase FL3: `rustman-cli flow`

Status: DONE · Blocks: none · Depends on: FL1, TA5 · Est: 1 day

- [x] FL3.1 `rustman-cli flow <SOURCE> --flow <NAME|ID> [--env] [--allow-protected] [--var] [--reporter ...]`; exit 1 when the flow ends through a `fail` path with no handler or a step fails. A failure with a connected fail port counts as passed in the output and the reports, so they agree with the exit status. A request that its own script skips now leaves through `ok`, not `fail`.

Exit criteria:
- [x] Integration test on the FL1 fixture (`the_golden_flow_runs`, and four more in `crates/rustman-cli/tests/cli.rs`).

---

## Phase PE1: Workspace find and replace

Status: DONE · Blocks: none · Depends on: G1 · Est: 3 days

- [x] PE1.1 `core::search`: over collections, folders and requests: name, URL, params, headers, bodies, scripts, descriptions, non-secret auth fields; literal or regex (`regex` 1.12 is already in `Cargo.lock` transitively; add it as a direct dependency of `rustman-core`, G2), case, whole word, scope. Regex size limit set so a pattern cannot blow memory.
- [x] PE1.2 Replace produces a list of `Change` (`crates/rustman-core/src/store.rs`), previewed, applied as one store transaction and one undo step.
- [x] PE1.3 UI: Ctrl+Shift+F panel (replaces the old Ctrl+Shift+F palette alias; also palette command "Find Across Workspace"); results grouped by request with highlighted snippets; per-hit checkbox; "Replace selected".

Exit criteria:
- [x] Replace a base URL across 2 collections, undo restores everything; secrets never matched.

## Phase PE2: Multi-select and bulk actions

Status: DONE · Blocks: none · Depends on: G1 · Est: 3 days

- [x] PE2.1 Tree selection with Ctrl/Shift click (`src/ui/sidebar/collections/*`); drag moves the selection.
- [x] PE2.2 Bulk: delete (one undo), move to folder, duplicate, set/remove header, set auth to inherit, run selected, export selected (native JSON, secrets left out; the file dialog itself is not covered by a test).

Exit criteria:
- [x] Each bulk action tested in reducer tests; undo restores the whole selection.

## Phase PE3: Compare across environments; variable matrix

Status: DONE · Blocks: none · Depends on: G1 · Est: 2 days

- [x] PE3.1 Request menu "Send in two environments": runs both (plain resolve and send; scripts are not run), opens the diff view (`src/ui/response/diff.rs`) with status/headers/body.
- [x] PE3.2 Environments view "Matrix": variables × environments table, missing cells marked, secret cells masked, edit in place.

Exit criteria:
- [x] Diff shows a differing field; matrix edit writes the right environment.

## Phase PE4: HAR import and export

Status: DONE · Blocks: CP3 · Depends on: G1 · Est: 2 days

- [x] PE4.1 `rustman-formats::har`: HAR 1.2 parse (never panics, fuzz test like `crates/rustman-formats/tests/fuzz_*.rs`) into an imported collection, optional "dedupe same method+URL" and "drop static assets"; registered in `FormatRegistry`.
- [x] PE4.2 Export history entries, a runner run or captures as HAR; secrets masked unless "include secrets".

Notes:
- Code: `crates/rustman-formats/src/har/`, `crates/rustman-core/src/capture/request.rs` (a captured call as an editable request), `src/app/update/import/history.rs`. `Capture` is the one model history, runs and captures are exported through.
- Repeats are calls with the same method, URL and body, not only the same method and URL, so different GraphQL calls to one address are all kept. Both filters are on by default, have a switch each in the Import dialog, and what they left out is counted in the import summary.
- History is exported from its header with an "Include secrets" switch; its `{{variables}}` take the values they have at export, and responses are not in the file because history does not keep them. A run is exported from "Save report", always without secrets, with only method, URL, status, time and size.
- A multipart body is imported as raw text with its boundary, not as form rows.
- Reports now also mask a password in a URL (`https://user:***@host`).

Exit criteria:
- [x] Chrome and Firefox HAR fixtures import; export re-imports equal.

---

## Phase PR0: Explicit request protocol

Status: DONE · Blocks: PR1-PR5 · Depends on: G1, G3 · Est: 1 day

- [x] PR0.1 `SavedRequest.protocol: Protocol { Http, WebSocket, SocketIo, Mqtt, Grpc }`, default `Http` skipped on write (decision 19); scheme inference kept for old files.
- [x] PR0.2 New-request menu offers each protocol; tab view switches editor by protocol. The menus offer WebSocket now; PR2, PR3 and PR4 each add their entry (`OTHER_PROTOCOLS` in `src/ui/sidebar/collections/menu.rs`) together with the editor, so no entry leads to an empty view.
- [x] PR0.3 Goldens unchanged for HTTP requests; new golden for each protocol (G3): `saved_request_protocols.json`.

Exit criteria:
- [x] Old collections load unchanged; `ws://` still opens the WebSocket editor.

## Phase PR1: Server-Sent Events

Status: DONE · Blocks: none · Depends on: PR0 · Est: 3 days

- [x] PR1.1 `rustman-http::events` with the parser in `rustman_core::sse` (scripts need it too): when the response is `text/event-stream`, stream it: parser for `event`, `data` (multi-line), `id`, `retry`, comments; never panics (fuzz).
- [x] PR1.2 App: live "Events" response tab (time, event, data preview, id), pause, filter, stop; JSON data pretty on select.
- [x] PR1.3 Body cap applies to stored events (last 10 000 events); test scripts run on stop with `pm.response.events`.

Exit criteria:
- [x] Wire test with a local SSE server; stop cancels the connection (`crates/rustman-http/tests/sse.rs`).

## Phase PR2: Socket.IO

Status: DONE · Blocks: none · Depends on: PR0 · Est: 4 days

- [x] PR2.1 Engine.IO v4 over WebSocket (handshake, ping/pong, upgrade from the WS URL path `/socket.io/?EIO=4&transport=websocket`), Socket.IO v4 packets: connect with auth payload, namespaces, event, ack, binary skipped with a note (decision 21).
- [x] PR2.2 Editor: URL, namespace, auth JSON, listeners (event names), emit composer (event + JSON args, ack wait); message log reusing the WebSocket log view.

Exit criteria:
- [x] Integration test against a minimal in-test Engine.IO server: connect, emit with ack, receive event.

## Phase PR3: MQTT

Status: DONE · Blocks: none · Depends on: PR0, G2 · Est: 4 days

- [x] PR3.1 `rumqttc` behind feature `mqtt` (decision 20): MQTT 3.1.1 and 5, TCP and TLS (reuse CA/client cert options), username/password, client id, clean session, keep-alive, last will. Only its packets and acknowledgement state are used, with TLS features off: they depend on `rustls-webpki` 0.102, which fails G2. The connection, TLS and keep-alive are in `rustman_http::mqtt`.
- [x] PR3.2 Editor: subscriptions (topic filter, QoS), publish composer (topic, QoS, retain, payload text/JSON/hex), message log with topic filter.

Exit criteria:
- [x] Integration test against `rumqttd` dev-dependency broker or a minimal in-test broker; G2 met. `crates/rustman-http/tests/mqtt.rs` runs both versions against an in-test broker, and TLS; the packet parsers are fuzzed.

## Phase PR4: gRPC unary

Status: DONE · Blocks: PR5 · Depends on: PR0, G2 · Est: 6 days

- [x] PR4.1 Feature `grpc` (decision 20): `tonic` (transport, tls via rustls), `prost-reflect`, `protox` (decision 22).
- [x] PR4.2 Descriptor sources per request: proto files plus import paths (stored as paths, read at send) or server reflection (`grpc.reflection.v1` with `v1alpha` fallback); descriptor cache per client, which the whole app shares, so tabs of one server read it once. **Load methods** reads it again, and changed files are noticed. Files with `edition` syntax are refused.
- [x] PR4.3 Method picker (service/method); request body as JSON with a generated template from the input message; metadata rows; deadline; TLS options from settings; `{{variables}}` in body and metadata. Proxies are not used. **Load methods** keeps an environment's secret from hosts outside its list.
- [x] PR4.4 Response: JSON of the reply, status code and message, headers and trailers; errors decoded (`grpc-status-details-bin` when present).
- [x] PR4.5 Scripts: pre-request and tests run with `pm.response.json()` on the reply.
- [x] PR4.6 Export `grpcurl` command in codegen.

Exit criteria:
- [x] Integration tests against an in-test server (raw HTTP/2 on `hyper`, so the bytes are checked too, not `tonic`): unary via proto file and via reflection; deadline exceeded maps to `DEADLINE_EXCEEDED`.
- [x] `--no-default-features` builds without gRPC and shows "this build has no gRPC support".

## Phase PR5: gRPC streaming

Status: DONE · Blocks: none · Depends on: PR4 · Est: 4 days

- [x] PR5.1 Server, client and bidi streaming: message composer sends one message at a time, "End stream", live received log, cancel. In runs, flows, load tests and the CLI nobody can type, so the message of the request is the only one sent and the timeout ends the call.
- [x] PR5.2 Test scripts run at stream end over `pm.response.messages` (a list of `{ data }` with `all()`, `idx(n)` and `count()`); the body is the JSON list of replies, at most the newest 10,000 or 10 MB.

Exit criteria:
- [x] Integration tests for each streaming kind.

---

## Verification

| Claim | How checked | Status |
|---|---|---|
| Every phase keeps `cargo test --workspace --all-targets` green | Run per commit | 2026-12-23: green except the two tests in Known issues that fail on this machine with and without the plan |
| `cargo test --no-default-features -p rustman -p rustman-cli` passes (no JS, no gRPC, no MQTT) | Run per commit | 2026-12-23: passes |
| fmt and clippy clean for touched crates, including new `rustman-serve` | `cargo fmt --check -p <crate>`, `cargo clippy -p <crate> --all-targets -- -D warnings` | 2026-12-23: every changed line is clean; the older lints and `rustman-cli` formatting in Known issues are still open |
| No outside hosts, listeners on loopback only | `tests/offline_guard.rs`, MK1.6 test | 2026-12-23: passes |
| New dependencies licensed and advisory-free | `cargo deny check` (G2) | 2026-12-23: passes |
| Parsers never panic (schema, thresholds, HAR, SSE, routes) | Seeded fuzz tests with `RUSTMAN_FUZZ_CASES` | 2026-12-23: the seeded fuzz tests pass |
| Saved formats unchanged unless intended | `src/golden_tests.rs`, G3 | 2026-12-23: pass; every intended change has its copy in `legacy/` |

### Manual smoke checklist
- [ ] Runner: `setNextRequest` loop with exit, retries, baseline record/compare, JUnit export.
- [ ] `pm.sendRequest` token refresh before a protected request.
- [ ] Contract failure shows JSON pointer.
- [ ] Waterfall tooltip on first and reused connection (hover the time in the response header).
- [ ] Load test 50 VUs 1 min from a collection, a folder and one request: charts move every second, thresholds pass and fail, Stop mid-run shows "Stopped early", past run opens and compares, HTML report opens offline. Watch the UI stay smooth at 100 VUs for 30 s (PF3 exit criterion).
- [ ] `rustman-cli load` in a terminal (live line) and piped (plain lines); Ctrl-C stops and reports.
- [ ] Vault: fresh install, migration from current DB, recovery key on a second user account. Also check each OS keyring for real (Windows Credential Manager entry `rustman`, macOS Keychain, GNOME Keyring/KWallet), a Linux build with vendored libdbus, and a headless Linux start showing the plaintext warning.
- [ ] Protected environment blocks POST until confirmed.
- [ ] Secret in a query and a host outside the allowed list show the warning; "Send anyway" sends; a history entry opens with its credentials; an export with a token typed in a body asks first.
- [ ] Mock: start, hit from curl, unmatched → create example.
- [ ] Proxy: capture `curl -x`, HTTPS with exported CA, breakpoint edit, HAR export.
- [ ] Flow: login → list → for-each detail, branch on 401. Drag requests from the tree, pan and zoom with a mouse and a touchpad, undo a move, run against a protected environment.
- [ ] Find/replace base URL across collections, undo.
- [ ] SSE, Socket.IO, MQTT, gRPC unary and bidi against local servers.

## Progress log

| Date | Phase | Commit | Notes |
|---|---|---|---|
| 2026-12-05 | TA1 | `4d70d5b` | Flow control landed. The commit also holds `cargo fmt` changes to unrelated files in `rustman-core` (`diff.rs`, `domain/environment.rs`, `domain/passthrough.rs`, `domain/variable.rs`, `dynamic.rs`, `example.rs`, `url.rs`, `lib.rs`) and `rustman-js` (`native.rs`, `tests/pm.rs`); formatting only. |
| 2026-12-06 | TA2 | this commit | `pm.sendRequest` landed. |
| 2026-12-06 | TA3 | d9b225e | JSON Schema checks, API specs and contract checks landed; import "keep spec" split out as TA3.11. |
| 2026-12-06 | TA4 | 3951804 | Baselines landed: core compare, `Batch` record/check, migration 10, runner UI, `--baseline`. Request saves now upsert so they keep baselines. |
| 2026-12-06 | TA5 | c673d2c | JUnit, HTML and JSON reports from `rustman-cli --reporter/--out` and the runner; `docs/github-action.md`. |
| 2026-12-08 | TA6 | `0b47e4a` | Retries per request, saved runs (migration 11), past runs and rerun of a saved run's failures in the runner. 2026-12-17: goldens `db_schema` and `saved_request_variants` blessed after review (additive: `runs`, `run_items`, `req-retry`); runner test helper now persists its collection (the `runs` foreign key rejected the write). |
| 2026-12-17 | PF1 | `0b47e4a` | Timings on responses, `pm.response.timings`, timing tooltip. TLS time is inside connect (reqwest does not split it). |
| 2026-12-17 | PF2 | `0b47e4a` | Load model, histogram, metrics and thresholds in `core::load`; executor crate `rustman-load`; migration 12 `load_runs`; `db_schema` golden blessed (legacy copy `db_schema_2026_12_pf2.json`). |
| 2026-12-17 | PF3 | `0b47e4a` | Load panel: form, live canvas charts, saved runs, compare, JSON and HTML export; entry points in the sidebar menus and palette. The 100-user frame-time criterion is not measured. |
| 2026-12-17 | PF4 | `0b47e4a` | `rustman-cli load` with thresholds, JUnit/JSON/HTML reports and exit codes 0/1/2; CLI tests pass. |
| 2026-12-17 | PE1 | `4abf0ff` | `core::search` (`Haystack`, `find`, `replace`), find panel and undo. Searches no auth fields (nothing non-secret to search); Ctrl+Shift+F no longer aliases the palette. TA6 and PF1-PF4 landed together in `0b47e4a`. |
| 2026-12-17 | PE2 | `0fb6ff0` | `core::bulk` (header set/remove, inherit auth, duplicates); Ctrl/Cmd and Shift click selection of request rows, bulk bar, bulk delete with one undo, move via the existing `apply_drop`, drag moves the selection, run selected (one collection), export selected. |
| 2026-12-17 | PE3 | `8002da9` | `core::compare` (`response_text`), `core::matrix`; dialog "Send in two environments" (palette, request row menu), matrix modal (Environments panel button, palette). Scripts are skipped in comparisons. PE2 is `0fb6ff0`. |
| 2026-12-22 | SV1 | this commit | Vault in `rustman-store` (XChaCha20-Poly1305, key in the OS keyring via `keyring` 3.6), sealing at the store boundary and for session tabs, migration 14 `vault_meta` with backup and vacuum, read-only on a wrong or missing key, recovery key export/import and "Require encryption" in Settings > Security, `rustman-cli --no-vault`. G4 review written. Tests: core, store, CLI and app pass (`--no-fail-fast`), and `--no-default-features` passes; `cargo test --workspace` stops only at the known `rustman-git` identity test. `cargo deny`: bans, licenses, sources ok; advisories fail on three `serde_json` RUSTSEC entries that predate SV1. |
| 2026-12-23 | TA3 | this commit | TA3.11, the last open task: an imported OpenAPI file is kept for contract checks. |
| 2026-12-23 | PF3 | this commit | PF3.6: load test screen redesigned. With it, one script editor with Help for requests, collections, folders, global scripts and flows (`src/ui/components/script_editor/`), and dialog fields filled like the page instead of grey. |
| 2026-12-23 | PR5 | `61ad6b8` | gRPC calls that stream, over the event log of PR1. Every phase is built; PF3 waits for its frame-time check by hand. |
| 2026-12-22 | PR4 | `19020b8` | gRPC unary calls through the normal transport, so runs, flows, load tests and the CLI send them too. `rustman_http::grpc::client::open` is what PR5 streams with. |
| 2026-12-22 | PR3 | `2c15b4d` | MQTT sessions; `rustman_http::tls` is what PR4 connects with. `serde_json` 1.0.157 closes three advisories; RUSTSEC-2026-0706 (`git2`) is ignored with a reason, since the affected call is never made. |
| 2026-12-22 | PR2 | `b35907a` | Socket.IO sessions; `protocol_options` and the live session view are what PR3 builds on. |
| 2026-12-22 | PR1 | `4425bfc` | Event streams with a live log that PR2, PR3 and PR5 reuse. |
| 2026-12-22 | PR0 | `fa00a35` | Requests store their protocol; new fixture only, no existing one changed. |
| 2026-12-22 | FL3 | `f8dcc42` | `rustman-cli flow` with the options, output and reports of `run`. |
| 2026-12-22 | FL2 | `4d9acd5` | Flow editor: canvas, inspector, live run, undo, keyboard, flows in the tree and in native exports; `iced_tiny_skia` 0.14.1. |
| 2026-12-22 | CP4 | `adfe40a` | Proxy rules: breakpoints with an editor, map remote, map local from a file or a mock, header changes, delays; migration 19. |
| 2026-12-22 | CP3 | `cffc560` | Capture view: proxy start and stop, live list, detail, open in tab, replay, save to a collection or as an example, HAR export, proxy settings for three shells. |
| 2026-12-22 | CP2 | `33169f6` | HTTPS interception per host with a local authority whose key is only stored sealed; G4 review written; export, replace and fingerprint in Settings. |
| 2026-12-22 | PE4 | `03dc2b0` | HAR 1.2 import with repeat and static-file filters, export of history and runs, secrets masked by default. |
| 2026-12-22 | CP1 | `228a974` | Forward proxy in `rustman-serve` with tunnels, host filter and a bounded capture buffer in core. |
| 2026-12-22 | MK4 | `f604ce7` | Mocks answer from the linked API spec and can refuse requests it does not allow; `rustman-cli mock` takes a spec file. |
| 2026-12-22 | MK3 | `911de92` | Mocks panel, call log, `{{mockUrl}}`, automatic start, example conditions in the Examples tab, `rustman-cli mock`. |
| 2026-12-22 | MK2 | `dca798c` | Templates in example headers and bodies, body conditions and status override on examples. |
| 2026-12-22 | MK1 | `809d24c` | `rustman-core::mock` (routes, example choice, options), new crate `rustman-serve` (loopback listener, mock server), migration 17 `mocks`. No way to start a mock yet: that is MK3. |
| 2026-12-22 | SV3 | `2552b1f` | Secret hygiene: masked history, leak warnings at send, masked script logs, export scan, migration 16. Not looked at in the running app. |
| 2026-12-22 | SV2 | `ef0a2bb` | Protected environments: migration 15, confirmation on send with a 10-minute snooze, tick for runs, load tests and comparisons, `--allow-protected`, coloured band and chip. Full workspace run: 1353 tests pass; the two failures are the known `rustman-git` identity and `rustman-http` proxy tests. |
| 2026-12-17 | FL1 | `ac65643` | `core::flow` (model, `validate`, async `run` over `Batch::run_step` with an injected pause), migration 13 `flows` table, `Change::PutFlow`/`DeleteFlow`, `flows/<id>.json` in the git store, `flow.json` golden. Native export of flows moved to FL2. |

## Known issues

| Issue | Where | Effect | Owner |
|---|---|---|---|
| `the_identity_is_the_one_git_itself_would_commit_with` fails | `crates/rustman-git/tests/vcs.rs:743`, `:764` | `cargo test --workspace` is red on this machine; not caused by this plan; likely the machine's git identity config | closed 2026-12-23: the test wrote Windows paths into git config files unescaped; the app was right |
| `cargo deny check advisories` fails on `serde_json` (RUSTSEC-2026-0649, -0650, -0659) | `Cargo.lock` | G2 cannot be fully met until `serde_json` is updated or the advisories are assessed; fails the same way without SV1 | closed: `serde_json` 1.0.157 |
| `cargo clippy -p rustman-core -- -D warnings` fails | `batch.rs`, `bulk.rs`, `contract.rs`, `flow/`, `matrix.rs`, `retry.rs`, `script.rs`, `script_chain.rs`, `domain/` | Lints of the current toolchain; none in files SV1 changed | closed 2026-12-23: all library crates are clean; `rust-version` is declared, so clippy no longer suggests newer APIs |
| `cargo fmt --check -p rustman-cli` reports diffs | `crates/rustman-cli/src/main.rs`, `args.rs` | CI gates `crates/*` fmt; diffs predate TA1 and were not formatted to keep TA1 small | closed 2026-12-23: formatted |
| `loopback_skips_the_environment_s_proxy_and_other_hosts_use_it` fails | `crates/rustman-http/tests/wire.rs:535` | red on this machine with and without TA2 (checked on a clean tree); depends on the machine's proxy settings | closed 2026-12-23: the test removed `http_proxy` after setting `HTTP_PROXY`, which are one variable on Windows; the app was right |
| `crates/rustman-http/src/cookies.rs` and `tests/wire.rs` show formatting-only changes | working tree | A blanket `cargo fmt -p rustman-http` during PF1 reformatted two files this plan does not touch; the revert was blocked, so the diff is still there and should be dropped (`git checkout -- <both files>`) or committed on its own before the PF1 commit | resolved: tree clean at `51c1138` |
| `a_request_s_own_timeout_beats_the_flag` can fail on a busy machine | `crates/rustman-cli/tests/cli.rs` | It allows 4 s for the whole CLI process; it took 6.5 s once with a second build running, and passes every time alone | closed 2026-12-23: the server now waits for the client, and the limit is 30 s against a flag of 60 s |
| Linking the app's tests with full debug info can fail with `LNK1102` (out of memory; the linker needs over 5 GB) | local builds on Windows | Build tests with `CARGO_PROFILE_DEV_DEBUG=0` and a separate `CARGO_TARGET_DIR` | workaround |
| A running `rustman.exe` locks `target/debug/rustman.exe` on Windows | local builds | `cargo test -p rustman` fails to link while the app is open; use another `CARGO_TARGET_DIR` or close the app | workaround |

## Critical files

- `crates/rustman-core/src/{batch.rs, run.rs, script.rs, checks.rs, secrets.rs, example.rs, json_path.rs, diff.rs, dynamic.rs}` and new `{load/ (done), past_run.rs (done), retry.rs (done), baseline.rs, schema.rs, contract.rs, flow.rs, search.rs}`
- `crates/rustman-js/src/{prelude.js, native.rs, lib.rs}`
- `crates/rustman-http/src/{transport.rs, client.rs, websocket.rs}` and new `{timing.rs (done), sse.rs, socketio.rs, mqtt.rs, grpc/}`
- `crates/rustman-store/src/{schema.rs, sqlite.rs}` and new `vault.rs`
- `crates/rustman-formats/src/{import/, codegen/}` and new `{har.rs, report.rs}`
- New crates `crates/rustman-load/` (done) and `crates/rustman-serve/`
- `crates/rustman-cli/src/{args.rs, main.rs, report.rs, load.rs}`
- `src/app/{request_ops.rs, scripting.rs, subscription.rs}`, `src/app/update/{runner.rs, request.rs}`, `src/state/{runner.rs, tabs.rs}`
- `src/ui/{runner.rs, response/, request/, sidebar/, settings/}` and new views `load/` (done), `capture/`, `flow/`, `mocks/`
- `tests/offline_guard.rs`, `src/golden_tests.rs`, `deny.toml`, `docs/DEVELOPMENT.md`, `docs/SECURITY_AUDIT.md`, `CHANGELOG.md`
