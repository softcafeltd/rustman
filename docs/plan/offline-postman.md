# Offline Postman-compatible client (fork of Rustman)

*Living document: update it as work lands. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published, so commits and PRs can cite them (`S1.4`, `P3.9`). To resume, read the dashboard and take the next unblocked phase.*

Last updated: 2026-12-01 · **3 / 7 phases done** (0 in review, 0 in progress, 4 not started)

Next unblocked work: A4 and J5 (P3 is done); C6 is in progress and its comparison with Postman's generator (C6.1) waits on permission to run it, see C6. A4.2 waits on the answer to the auth-types question below.

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|-------|------|--------|--------|------------|
| S1 | Security and network audit, lockdown | DONE | all | none |
| V2 | Collection variables and resolution order | DONE | P3, J5, C6 | S1 |
| P3 | Postman v2.1 lossless import/export (variables, events, auth) | DONE | J5, Q7 | V2 |
| A4 | Auth parity with Postman | NOT STARTED | Q7 | S1 |
| J5 | JS engine and `pm.*` shim for pre/post scripts | NOT STARTED | Q7 | P3, V2 |
| C6 | cURL generation parity | IN PROGRESS | Q7 | V2 |
| Q7 | Parity test suite and offline verification | NOT STARTED | release | all |

Gates (hard stops before release):

| Gate | Condition | Met |
|------|-----------|-----|
| G1 | App makes zero network connections except to user-entered request URLs | Partly: static guard `tests/offline_guard.rs` passes; runtime capture on an offline machine is Q7.3 |
| G2 | Real Postman v2.1 export round-trips with no field loss | Yes for collections, on fixtures: row descriptions, URL path variables and variable types now round-trip. Not yet diffed against a real Postman export (Q7 smoke list). Environment files still lose `type` (reported on import) |
| G3 | Imported Postman scripts run unchanged | No: scripts are kept and exported but not run until J5 |

Commits so far:

| Commit | Summary | Tasks |
|--------|---------|-------|
| `abc6898` | Remove self-update and external link opening | S1.1, S1.2 |
| `77f9249` | Security audit document, dependency tree review | S1.3 (part), S1.9 (part) |
| `944257a` | Vendor rustman-engine and the editor fork | S1.4 |
| `dcf258b` | Clear advisories, cargo-deny config, offline guard test, remove sample request | S1.3, S1.5-S1.9 |
| `9c40717` | Collection variables, dynamic variables, Variables dialog, migration 4 | V2.1-V2.6 |
| `e5549af` | Postman passthrough, environment import/export, migration 5 | P3.1-P3.7 |
| `bb70b9d` | Row descriptions, URL path variables, typed collection variables | P3.8, P3.9 |

## Context

Goal: own Postman alternative that works without internet, forked from this repo (D1). Needed: send request, auth, collection variables, pre/post scripts, Postman import/export, cURL generation, and a security and data-collection audit.

Rustman already had: request sending (`crates/rustman-http`, `src/app/request_ops.rs`), auth Bearer/Basic/API key/Cookie/JWT (`crates/rustman-core/src/domain/model.rs:106-163`), Postman v2.0/2.1 import and v2.1 export (`crates/rustman-formats/src/import/postman.rs`), cURL import/export (`crates/rustman-formats/src/curl/`), and a SQLite store (`crates/rustman-store`). Its scripting language is its own (`rustman-engine`), not JavaScript.

## Audit findings

The full audit with severities is in `docs/SECURITY_AUDIT.md`. This table is the evidence behind the tasks in this plan.

| Finding | Evidence | Status |
|---------|----------|--------|
| Self-update called GitHub and could replace the binary | `crates/rustman-update/src/release.rs:12` (deleted) | Fixed in S1.1 |
| Browser links and a hidden creator card | `src/app/update/app_msg.rs:237`, `src/ui/settings/about.rs` | Fixed in S1.2 |
| "Try a sample request" sent a request to `httpbin.org` | `src/ui/start.rs:19` (removed) | Fixed in S1.6 |
| Engine and editor fork fetched from GitHub at build time | `Cargo.toml` git dependencies | Fixed in S1.4 (`vendor/`) |
| 30 dependency advisories | `cargo audit` | 28 fixed by updates; 2 build-time-only ignored in `deny.toml` |
| No telemetry or analytics crates | `cargo tree`, `Cargo.lock`, `tests/offline_guard.rs` | Verified |
| Git clone, fetch, pull, push contact the user's remote | `crates/rustman-git/src/vcs/remote.rs` | Kept as explicit user actions (D9) |
| Secrets stored in plaintext in SQLite | `crates/rustman-store` | Accepted, files created 0700/0600 on Unix (D10) |
| Collection variable values are committed to Git and exported | `Collection.variables` | Accepted, as in Postman (audit F17) |
| Postman import ignored collection `variable` and `event` | `postman.rs` before `e5549af` | Fixed in P3.1, P3.2 |
| Import drops URL path variable values and row descriptions | `postman.rs` URL and header structs | Fixed in P3.9 |
| Scripts are Rustman's language, not JavaScript | `crates/rustman-script` | Open (J5) |

## Decisions log

| # | Decision | Rationale | Status |
|---|----------|-----------|--------|
| D1 | Fork this repo, keep all features, remove only non-user network code | User choice | AGREED |
| D2 | Embed pure-Rust JS engine (boa_engine) with a `pm.*` shim implemented in Rust | Postman scripts are JS; imports must run unchanged offline | AGREED |
| D2a | `pm.*` API (environment, variables, collectionVariables, request, response, test, expect) is native Rust exposed to boa; no bundled JS libraries (chai, lodash, crypto-js). `require()` is a short native allowlist (base64, SHA/HMAC, MD5, uuid) | Keeps binary small and CPU low | AGREED |
| D2b | boa initialises lazily, only when a request with scripts is sent; scripts run off the UI thread; parsed scripts cached per collection | No idle CPU cost | AGREED |
| D2c | Cargo feature `js-scripts` (default on) compiles the interpreter out; scripts then import/export but do not run | Smaller build option | AGREED |
| D2d | J5.0 spike gates the work: binary growth under 8 MB, typical script under 20 ms; otherwise revisit approach before building the shim | Fail early | AGREED |
| D3 | Fidelity = v2.1 lossless round-trip plus behavioral parity; UI stays Rustman's | User choice | AGREED |
| D4 | Remove self-update and browser-opening at compile level, not just by default | Hard guarantee of no outbound calls | AGREED (done, S1.1, S1.2) |
| D5 | Vendor `rustman-engine` and `iced-code-editor` fork into `vendor/` | Offline builds, supply chain control | AGREED (done, S1.4) |
| D6 | Schema changes as numbered rusqlite migrations in `crates/rustman-store/src/schema.rs` (`MIGRATIONS`) | Repo convention overrides the Flyway rule; no Flyway in this stack | AGREED |
| D7 | Collection variables stored as a JSON column, not a table; only environment over collection layering for now; scripts read environment values only until J5 adds `pm.collectionVariables` | Matches how requests are stored; scope kept small | AGREED |
| D8 | Postman fields Rustman has no model for are kept in `Collection.passthrough`, keyed by request or folder id, not as fields on requests and folders | Keeps the request, tab, session and git shapes unchanged, so no tab or golden file changes | AGREED |
| D9 | Git remote operations stay as explicit user actions from Source Control | They only contact a remote the user configured, never at boot | AGREED, revisit if compiling them out is wanted |
| D10 | No at-rest encryption of secrets for now | A key beside the database adds little; an OS keyring adds platform dependencies; restrictive file permissions already apply | AGREED, revisit for shared machines |
| D11 | Row descriptions are a `description: String` field on `KeyValue` and `FormField`, skipped on write when empty | Visible and editable in the UI; old files, git JSON and goldens keep their shape | AGREED |
| D12 | URL path variables are a real `SavedRequest.path_variables` list (also on `Request` and the tab), one row per `:name` segment, applied after `{{variable}}` expansion on send, cURL copy and the CLI | Lossless export, and Postman applies them when sending | AGREED |
| D13 | Collection variables are a dedicated `Variable` (key, initial `value`, optional local `current`, `kind` default or secret, `enabled`, `description`). The current value wins when set, is never exported or committed; a secret's initial value is also left out of shared files and git | Matches Postman's initial and current values without more fields on `KeyValue` | AGREED |
| D14 | No migration 6: `variables_json` and request JSON are JSON columns, and the new fields have serde defaults | Old rows open as they were; nothing to rewrite | AGREED |
| D15 | Environments stay a name-to-value map: no `type`, no current-value split. A secret-typed value in an imported environment file is kept as plain text and reported | Changing the environment model touches the store, git and the environment editor; not needed for collection round-trips | AGREED, revisit if wanted |

---

# Phase S1: Security and network audit, lockdown
Status: DONE · Blocks: all · Depends on: none · Est: 2-3 days

- [x] S1.1 Remove `rustman-update` dependency and `self-update` feature, UI card, banner, boot check (`Cargo.toml`, `src/app/update/updater.rs`, `src/ui/settings/about.rs`)
- [x] S1.2 Remove `AppMsg::OpenUrl` and every link-opening in the UI (`src/app/update/app_msg.rs`); opening a saved response file stays
- [x] S1.3 Dependency review plus `cargo audit` and `cargo deny` (advisories, bans, sources, licenses). 28 of 30 advisories fixed by lockfile updates and bumps (calamine 0.39, rusqlite 0.41, zip 9); 2 build-time-only ones and 2 unmaintained notices ignored with reasons in `deny.toml`; `cargo deny check` passes
- [x] S1.4 Vendor `rustman-engine` and the `iced-code-editor` fork; remove git deps and `[patch.crates-io]`; build with `--offline`
- [x] S1.5 Git remote operations: kept as explicit user actions (D9)
- [x] S1.6 Egress guard `tests/offline_guard.rs` (no hard-coded outside hosts, no git sources, no updater or telemetry crates); removed the httpbin sample-request button. Runtime capture stays in Q7.3
- [x] S1.7 Secret storage reviewed; no at-rest encryption for now (D10)
- [x] S1.8 TLS options, redirect handling, cookie jar scope and script sandbox reviewed, no change needed
- [x] S1.9 `docs/SECURITY_AUDIT.md` written with findings, severity, fix status

## 1. Backend Architecture
- `rustman-update` crate and its call sites deleted; the `self-update` feature is gone rather than default-off.
- Vendored sources live in `vendor/rustman-engine` (v0.1.1) and `vendor/iced-code-editor` (v0.3.13 fork), excluded from the workspace. Benches and the `criterion` dev-dependency were dropped from the editor.

## 2. Database Schema & Flyway Migrations
- None.

## 3. Frontend Integration Requirements
- Settings, About lost the Updates card, the update banner and the "Check on launch" toggle. `Message::Update` is gone. The legacy `auto_check_updates` field stays in the saved session, always `false`, so old files and goldens still load.

### Exit criteria
- [x] `cargo tree` has no updater, no analytics crates
- [x] G1 static egress guard passes (runtime capture pending Q7.3)
- [x] `cargo build --offline` succeeds with vendored deps (registry crates come from the local cargo cache)
- [x] `cargo audit` clean or each advisory triaged in the audit doc

Left over from S1: `cargo vendor` for registry crates on a fresh offline machine (Q7.5).

---

# Phase V2: Collection variables and resolution order
Status: DONE · Blocks: P3, J5, C6 · Depends on: S1 · Est: 3-4 days

- [x] V2.1 `variables` on `Collection` (`crates/rustman-core/src/domain/collection.rs`); a `Vec<KeyValue>` then, a `Vec<Variable>` since P3.8
- [x] V2.2 Resolution order: environment (script-set values land there) over collection, via `domain::environment::layered`, used by send, cURL copy, URL preview, WebSocket URL and `rustman-cli`. Multi-pass substitution and a global scope are deferred (D7)
- [x] V2.3 Dynamic variables `{{$guid}}`, `{{$randomUUID}}`, `{{$timestamp}}`, `{{$isoTimestamp}}`, `{{$randomInt}}`, generated locally (`crates/rustman-core/src/dynamic.rs`)
- [x] V2.4 Variable enabled flag. `type` and initial versus current value moved to P3.8
- [x] V2.5 Collection variable editor: "Variables…" in a collection's menu opens a dialog on the shared `kv_table` (`src/ui/layout/dialogs/variables.rs`)
- [x] V2.6 Migration 4 adds `collections.variables_json`; `db_schema.json` and `db_rows.json` goldens blessed

## 1. Backend Architecture
- `AppState::effective_env()` layers the active tab's collection variables under the active environment. Resolution still takes one `AppEnvironment`, so `ResolvedRequest` and `Runner` are unchanged.
- A first row wins when a name repeats, matching the environment editor.

## 2. Database Schema & Flyway Migrations
- Migration 4 in `crates/rustman-store/src/schema.rs` adds `collections.variables_json TEXT NOT NULL DEFAULT '[]'`, a JSON list of rows like request data (D7). `PutCollection` replaces name and variables.

## 3. Frontend Integration Requirements
- `Collection.variables: [{id, key, value, enabled}]`, edited in the dialog and saved with Save. The URL bar's expanded preview uses the full scope.

### Exit criteria
- [x] Unit tests for each precedence pair (`environment::tests`), plus send-to-wire and CLI tests
- [x] Golden fixtures blessed deliberately (only the two DB goldens changed; the legacy database case is covered in code by `AUG_2026_SCHEMA` and a pre-variables test, so no `legacy/` file applies; file formats are unchanged because empty variables are not serialized)
- [x] Old DB opens and migrates

Not checked by eye: the dialog's layout (a test confirms it builds).

---

# Phase P3: Postman v2.1 lossless import/export
Status: DONE · Blocks: J5, Q7 · Depends on: V2 · Est: 4-5 days

- [x] P3.1 Import collection `variable[]` into collection variables (value as text, `disabled` kept)
- [x] P3.2 Import `event[]` at collection, folder and request level, kept verbatim in the collection's passthrough and written back on export. Not run until J5; the import summary says so (D8)
- [x] P3.3 Folder-level and collection-level `auth` inheritance incl. `noauth`: already applied at import (flattened into each request), so sending is unchanged; export writes each request's effective auth, which Postman treats the same
- [x] P3.4 Preserve unknown fields (`description`, `protocolProfileBehavior`, `response[]` examples, `info` extras, request extras like `proxy`) for export. Row descriptions and path variables: see P3.9
- [x] P3.5 Export v2.1 with variables, kept events and fields, auth, folders; kept entries of a deleted request or folder are not written
- [x] P3.6 Postman environment file import/export: the file picker detects an environment file, and an environment's menu has "Export…". Disabled values are left out with a warning
- [x] P3.7 Fixture round-trip tests: `postman-v2.1-scripted.json` (variables, scripts at every level, saved examples), plus import through the database and export, and copies re-keying their entries
- [x] P3.8 Variable `type` (default, secret) and separate initial and current values. Collection variables are `Variable`s (D13): the Variables dialog has a lock toggle per row (secret values show as dots) and a Current value column; import and export carry `type` and `description`; export and git leave out current values and secret initial values; a pull keeps the local ones. Environment files: see D15
- [x] P3.9 Row-level `description` on headers, params, form fields and collection variables, and URL path variable values (`:id` with `url.variable`). Descriptions import (text or `{content, type}`), export and survive URL edits; headers, params and path variables have a Description column. Path variables have their own table under Params and fill the `:name` segments on send, cURL copy and the CLI. Form-field descriptions are kept and exported but have no editor yet

## 1. Backend Architecture
- `Collection` gains `passthrough` (`crates/rustman-core/src/domain/passthrough.rs`): unknown `info` and root fields, plus a map of unknown folder and request fields keyed by id. Requests, folders and tabs are untouched by it (D8).
- P3.9: `KeyValue` and `FormField` gain `description`; `SavedRequest`, `Request` and the tab gain `path_variables`, kept in step with the URL by `sync_path_variables` (exact, on URL edits) and `with_declared_path_variables` (additive, when a request opens). `url::apply_path_variables` fills the segments and `url::path_variable_names` finds them. The saved tab snapshot and request JSON skip the new fields when empty, so no golden changed.
- P3.8: `crates/rustman-core/src/domain/variable.rs`; `secrets::strip_variable_secrets` runs inside `strip_collection_secrets`; `keep_local_secrets` takes the local variables as a third argument.
- Per-level script models and execution order move to J5, which reads the kept `event` entries.
- `crates/rustman-formats/src/import/postman_environment.rs` reads and writes Postman environment files.

## 2. Database Schema & Flyway Migrations
- Migration 5 adds `collections.passthrough_json TEXT NOT NULL DEFAULT '{}'`. Files written before it, and collections with nothing kept, serialize exactly as before.
- P3.8 and P3.9 need no migration (D14). A storage test round-trips a secret variable with a current value.

## 3. Frontend Integration Requirements
- Import summary lists what was kept but not applied. The environment menu gains "Export…"; the import file picker also accepts environment files.
- Params tab: a Description column, and a Path variables table (fixed keys, enabled toggle, value, description) when the URL has `:name` segments. Headers tab: a Description column. Variables dialog: lock toggle, masked values, Current value column (empty means use the initial value); descriptions of collection variables are not editable there.

### Exit criteria
- [x] G2 met for collections, on fixtures (real-export diff stays in Q7)
- [x] Fuzz tests over import still deterministic and panic-free

Not checked by eye: the environment "Export…" entry, the file picker, the Description columns, the Path variables table, and the Variables dialog's lock toggle and Current value column (tests confirm they build and their messages work).

---

# Phase A4: Auth parity with Postman
Status: NOT STARTED · Blocks: Q7 · Depends on: S1 · Est: 3 days

- [ ] A4.1 Map Postman auth types: noauth, bearer, basic, apikey, jwt (exist)
- [ ] A4.2 Add digest auth, OAuth 2.0 token in header (manual token, plus client-credentials and password grants against a user-supplied token URL), AWS Sigv4 (hmac and sha2 already in deps); Hawk and NTLM only if wanted (open question)
- [ ] A4.3 Auth inheritance from folder and collection ("Inherit auth from parent") as a live setting instead of flattening at import
- [ ] A4.4 `{{variables}}` supported in every auth field

## 1. Backend Architecture
- New variants in `AuthKind`/`Auth<S>` (`model.rs:106,163`); signing in `crates/rustman-http/src/auth.rs`.

## 2. Database Schema & Flyway Migrations
- Auth is serialized in request JSON; add fields with serde defaults, no table change. Golden tests updated.

## 3. Frontend Integration Requirements
- Auth tab selector gains the new types plus "Inherit"; fields per type.

### Exit criteria
- [ ] Wire tests assert exact `Authorization` header bytes per type against known vectors

---

# Phase J5: JS engine and `pm.*` shim
Status: NOT STARTED · Blocks: Q7 · Depends on: P3, V2 · Est: 7-10 days (largest)

- [ ] J5.0 Spike: embed boa, run a typical Postman script, measure binary size delta, cold start and CPU time against budget D2d
- [ ] J5.1 New crate `rustman-js` implementing `ScriptHost` over `boa_engine` (pure Rust, no network)
- [ ] J5.2 Extend `ScriptInput`/`Effect` (`crates/rustman-core/src/script.rs`) for collection, local and global variables, request mutation (url, method, headers, body), and response (code, status, headers, body, responseTime, size, cookies)
- [ ] J5.3 `pm.environment`, `pm.collectionVariables`, `pm.variables`, `pm.globals` get/set/unset/has/replaceIn/toObject
- [ ] J5.4 `pm.request` (headers add/upsert/remove, url, body, method), `pm.response` (`json()`, `text()`, `to.have.status`, `code`, `headers`)
- [ ] J5.5 `pm.test(name, fn)`, `pm.expect` (chai-style subset: equal, eql, include, property, a/an, below/above, exist, ok, true/false, null, empty, length), console.log/info/warn/error
- [ ] J5.6 `pm.info`, `pm.cookies` (read); `pm.sendRequest` stays unsupported and warns (scripted network would break G1)
- [ ] J5.7 `require()` for a small offline allowlist (base64, SHA/HMAC, MD5, uuid; others only if wanted, open question)
- [ ] J5.8 Sandbox: instruction and time limit, memory cap, no fs, no network
- [ ] J5.9 Replace `rustman-script` wiring in app and CLI; keep `rustman-engine` behind a language toggle or remove it
- [ ] J5.10 Run hierarchy: collection, then folder, then request pre-script; test scripts in the same order after the response; `pm.execution.setNextRequest` ignored with a warning
- [ ] J5.11 Cargo feature `js-scripts` gating `rustman-js` (D2c)
- [ ] J5.12 Lazy init and per-collection parsed-script cache (D2b)
- [ ] J5.13 Read scripts from the `event` entries kept in `Collection.passthrough` (P3.2), keep them in sync when a script is edited, and remove the "scripts are not run" import warning

## 1. Backend Architecture
- Engine instantiated per run; `pm` object built from `ScriptInput`; effects collected as in the current `Effect` flow so `ScriptsOutcome::apply_to` keeps working.
- Scripts live in `Collection.passthrough.items[<id>].event` today; J5.13 decides whether they move into real fields.

## 2. Database Schema & Flyway Migrations
- None expected beyond P3; revisit in J5.13.

## 3. Frontend Integration Requirements
- Script editor language label JavaScript; Tests tab results (pass or fail with assertion message) and the Console tab already exist; add per-script timing and error line numbers.

### Exit criteria
- [ ] G3 met on a corpus of real Postman scripts
- [ ] Infinite-loop script aborted by the limit without freezing the UI
- [ ] Documented list of unsupported `pm.*` APIs

---

# Phase C6: cURL generation parity
Status: IN PROGRESS · Blocks: Q7 · Depends on: V2 · Est: 1-2 days

- [ ] C6.1 Compare `crates/rustman-formats/src/curl/` export output with Postman's "Code, cURL" on a fixture matrix (methods, JSON, form, multipart and GraphQL bodies, all auth types, query, headers, cookies). Blocked on running Postman's own generator (`postman-code-generators` 2.1.1, installed in the scratchpad) over the matrix; the sandbox denied running it, so the comparison has not been done and nothing is claimed about parity yet
- [ ] C6.2 Fix differences (quoting, `--location`, `--request`, `--header`, `--data-raw`, `--form`)
- [x] C6.3 Variables resolved with full scope, auth applied, script-set headers included: the exporter reads the resolved request, so it follows send; path variables (P3.9) and collection variables (V2) already flow in
- [ ] C6.4 Windows cmd and PowerShell quoting variants kept. Import already reads both; export writes bash quoting only. Open: whether export should offer the two variants too

## 1. Backend Architecture
- `ResolvedRequest` to cURL exporter only; no new I/O.
- Done so far: a 21-row matrix test in `crates/rustman-formats/src/curl/generator.rs` exports each request and parses it back; no exporter bug found. Postman's known differences (from memory, unverified): `curl --location '<url>'` first, `--request` only for some methods, `--form 'k="v"'` quoting.

## 2. Database Schema & Flyway Migrations
- None.

## 3. Frontend Integration Requirements
- Existing Copy as cURL (Ctrl/Cmd+E) unchanged; the "Keep `{{variables}}`" option stays.

### Exit criteria
- [ ] Snapshot tests per matrix row (after C6.1 settles the target output)
- [x] Round trip: export then `curl::parse` equals the original request (a 21-row matrix in `generator.rs`: methods, JSON, text, urlencoded and multipart forms, GraphQL, bearer and API key auth, query, fragment, empty header)

---

# Phase Q7: Parity test suite and offline verification
Status: NOT STARTED · Blocks: release · Depends on: all · Est: 2-3 days

- [ ] Q7.1 Corpus of real Postman collections (with scripts, variables, auth) as fixtures
- [ ] Q7.2 `cargo test --workspace --all-targets` green on a clean CI run. Two tests fail on the Windows development machine for environment reasons: `the_identity_is_the_one_git_itself_would_commit_with` ("bad config line 2") and `loopback_skips_the_environment_s_proxy_and_other_hosts_use_it` ("No such host is known"). Confirm they pass elsewhere
- [ ] Q7.3 Manual smoke on a machine with the network disabled, with a packet capture showing only the user's request URL is contacted
- [ ] Q7.4 Update `CLAUDE.md`, `readme.md`, `docs/DEVELOPMENT.md`: remove the updater, `self-update` feature, update-check and git-tag claims; the About page text is already updated
- [ ] Q7.5 `cargo vendor` of registry crates, committed with its cargo config, so a fresh offline machine can build
- [ ] Q7.6 Clean the two `APP_ID` and similar warnings if still present, and decide whether to put the app package under `[workspace.lints]`

### Exit criteria
- [ ] All gates G1 to G3 met

## Verification

| Claim | Status |
|-------|--------|
| No outbound traffic except user request | Static guard passes; runtime capture not done (Q7.3) |
| Postman v2.1 round-trip lossless | Passes on fixtures for variables (with type), scripts, row descriptions, path variables, examples; not yet diffed against a real Postman export; environment `type` not carried (D15) |
| Postman scripts run unchanged | Not started (J5) |
| cURL matches Postman | Not started (C6) |
| Dependency advisories | `cargo audit` shows 2 ignored build-time-only items; `cargo deny check` passes |
| Old databases upgrade | Tested for migrations 4 and 5 |

Manual smoke checklist:
- [ ] Disable the network adapter; launch; import a real Postman collection; run a request against a local server
- [ ] Open a collection's Variables dialog, add a variable, send a request that uses it
- [ ] Import a Postman environment file, export it again, and import it a second time
- [ ] A collection variable changed by a script is visible on the next request (after J5)
- [ ] Export, re-import into real Postman (on a machine with internet) and diff

## Open questions for user
- Which auth types beyond the current ones: Digest, OAuth 2, AWS Sigv4, Hawk, NTLM? (A4.2)
- Which `require()` libraries must scripts support? (J5.7)

Answered: git remote operations kept (D9), secrets stay unencrypted (D10), dependencies vendored (D5).

## Critical files
- `Cargo.toml`, `deny.toml`, `tests/offline_guard.rs`
- `vendor/rustman-engine`, `vendor/iced-code-editor`
- `crates/rustman-core/src/{script.rs,template.rs,dynamic.rs,domain/model.rs,domain/collection.rs,domain/environment.rs,domain/passthrough.rs,domain/group.rs,domain/resolved.rs}`
- `crates/rustman-formats/src/import/{postman.rs,postman_environment.rs}`, `crates/rustman-formats/src/curl/`
- `crates/rustman-http/src/{auth.rs,transport.rs}`
- `crates/rustman-script/src/lib.rs` (replace or complement with the new `rustman-js`)
- `crates/rustman-store/src/{schema.rs,collections.rs}`
- `crates/rustman-cli/src/main.rs`
- `src/app/{request_ops.rs,scripting.rs,tree.rs}`, `src/app/update/{import.rs,import/clash.rs,sidebar/variables_dialog.rs}`
- `src/ui/layout/dialogs/variables.rs`, `src/ui/sidebar/environments/mod.rs`
- `src/golden_tests.rs`, `tests/fixtures/golden/`, `crates/rustman-formats/tests/fixtures/`
- `docs/SECURITY_AUDIT.md`
