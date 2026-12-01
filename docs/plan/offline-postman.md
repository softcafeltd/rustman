# Offline Postman-compatible client (fork of Rustman)

*Living document. Copy to `docs/plan/offline-postman.md` on first implementation step. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published.*

Last updated: 2026-12-01 · **0 / 7 phases done**

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|-------|------|--------|--------|------------|
| S1 | Security and network audit, lockdown | IN REVIEW | all | none |
| V2 | Collection variables and resolution order | IN REVIEW | S4, S5 | S1 |
| P3 | Postman v2.1 lossless import/export (variables, events, auth) | IN PROGRESS | S4, S5 | V2 |
| A4 | Auth parity with Postman | NOT STARTED | none | S1 |
| J5 | JS engine and `pm.*` shim for pre/post scripts | NOT STARTED | S6 | P3, V2 |
| C6 | cURL generation parity | NOT STARTED | none | V2 |
| Q7 | Parity test suite and offline verification | NOT STARTED | release | all |

Gates:

| Gate | Condition | Met |
|------|-----------|-----|
| G1 | App makes zero network connections except to user-entered request URLs (proved by test) | no |
| G2 | Real Postman v2.1 export round-trips with no field loss | no |
| G3 | Imported Postman scripts run unchanged | no |

## Context

Goal: own Postman alternative, no internet, forked from this repo (decision: fork, keep all features, remove non-user network code). Needed: send request, auth, collection variables, pre/post scripts, Postman import/export, cURL generation, and a security/data-collection audit.

Rustman already has: request sending (`crates/rustman-http`, `src/app/request_ops.rs`), auth Bearer/Basic/API key/Cookie/JWT (`crates/rustman-core/src/domain/model.rs:106-163`), Postman v2.0/2.1 import and v2.1 export (`crates/rustman-formats/src/import/postman.rs`), cURL import/export (`crates/rustman-formats/src/curl/`), SQLite store (`crates/rustman-store`).

## Audit findings

Network and data-collection audit (static, so far):

- No telemetry, analytics, or tracking crates found (grep for telemetry/analytics/sentry/posthog/mixpanel: only UI text `src/ui/settings/about.rs:27`, `src/ui/start.rs:33` claiming none). Needs dependency-tree verification (S1.3).
- Only non-user outbound network: `crates/rustman-update/src/release.rs:12` calls `https://api.github.com/repos/rust-man-org/rustman/releases/latest`; downloads allow-listed to `github.com`/`githubusercontent.com` (`release.rs:41`). Gated by feature `self-update` (default on), launch check opt-in.
- `open::that(url)` at `src/app/update/app_msg.rs:237` opens a URL in the system browser (`AppMsg::OpenUrl`); `src/app/update/response.rs:119` opens a saved file.
- Git clone/fetch/pull/push shell out to system git (`crates/rustman-git/src/vcs/remote.rs`): user-initiated network.
- Script engine is `rustman-engine`, a git dependency fetched from GitHub at build time (`Cargo.toml` tag `v0.1.1`); editor fork also fetched from GitHub. Build-time only, but supply chain risk: vendor both.
- Gap vs. requirement: Postman import ignores collection `variable` and `event` (no handling in `postman.rs`); variables are environment-only (readme "What works and what does not"); scripts are not JavaScript.
- Secrets: stored plaintext in local SQLite; stripped from git commits and exports unless "Include secrets".
- `ignore certificate errors` option exists; must stay explicit and visible (status bar chip exists).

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
| D4 | Remove self-update and browser-opening at compile level, not just by default | Hard guarantee of no outbound calls | AGREED |
| D5 | Vendor `rustman-engine` and `iced-code-editor` fork into repo (`vendor/`) | Offline builds, supply chain control | NOT YET DISCUSSED |
| D7 | Collection variables stored as a JSON column, not a table; only environment > collection layering now; scripts read environment values only until J5 adds `pm.collectionVariables` | Matches how requests are stored; scope kept small | AGREED |
| D8 | Postman fields Rustman has no model for are kept in `Collection.passthrough`, keyed by request/folder id, not as fields on requests and folders | Keeps the request, tab, session and git shapes unchanged, so no tab or golden file changes | AGREED |
| D6 | Schema changes as numbered rusqlite migrations in `crates/rustman-store/src/schema.rs` (`MIGRATIONS`) | Repo convention overrides Flyway rule; no Flyway in this stack | NOT YET DISCUSSED |

---

# Phase S1: Security and network audit, lockdown
Status: IN REVIEW · Blocks: all · Depends on: none · Est: 2-3 days

- [x] S1.1 Remove `rustman-update` dependency and `self-update` feature, UI card, banner, boot check (`Cargo.toml`, `src/app/update/updater.rs`, `src/ui/settings/about.rs`)
- [x] S1.2 Remove or no-op `AppMsg::OpenUrl` and any link-opening in UI (`src/app/update/app_msg.rs:237`); keep file open only if user confirms
- [x] S1.3 `cargo tree -e normal` review; run `cargo audit` and `cargo deny` (advisories, bans, sources); record results in this file (30 advisories fixed by lockfile updates, 2 build-time-only ones ignored with reasons in `deny.toml`; `cargo deny check` passes)
- [x] S1.4 Vendor `rustman-engine` and `iced-code-editor` fork; remove git deps and `[patch.crates-io]`; build with `--offline`
- [x] S1.5 Decide git remote ops (clone/fetch/pull/push): keep as explicit user action, label as network, or disable via feature (decision: keep as explicit user actions; they only run from Source Control buttons. Revisit if you want them compiled out)
- [x] S1.6 Egress guard: `tests/offline_guard.rs` (static: no hard-coded outside hosts, no git sources, no updater or telemetry crates). Also removed the httpbin "Try a sample request" button. Runtime capture with the network disabled stays in Q7.3
- [x] S1.7 Review secret storage; evaluate encrypting auth secrets at rest (OS keyring `keyring` crate or SQLCipher) and record decision
- [x] S1.8 Review TLS options, redirect handling (`crates/rustman-http/src/redirect.rs`), cookie jar scope, script sandbox limits
- [x] S1.9 Write `docs/SECURITY_AUDIT.md` with findings, severity, fix status

## 1. Backend Architecture
- Delete crate `rustman-update` and its call sites; `self-update` feature removed rather than default-off.
- Optional cargo feature `git-remote` if S1.5 keeps it.

## 2. Database Schema & Flyway Migrations
- None.

## 3. Frontend Integration Requirements
- Remove Settings → About → Updates card, update banner, "Check on launch" toggle. Message enum drops `Message::Update(UpdateMsg)`.

### Exit criteria
- [x] `cargo tree` has no updater, no analytics crates
- [x] G1 egress guard passes (static; runtime capture pending Q7.3)
- [x] Offline `cargo build --offline` succeeds with vendored deps (registry crates from the local cargo cache; `cargo vendor` still needed for a fresh machine)
- [x] `cargo audit` clean or each advisory triaged in the audit doc

---

# Phase V2: Collection variables and resolution order
Status: IN REVIEW · Blocks: S4, S5 · Depends on: S1 · Est: 3-4 days

- [x] V2.1 Add `variables: Vec<KeyValue>` to `Collection` (`crates/rustman-core/src/domain/collection.rs:11`)
- [x] V2.2 Resolution order: environment (script-set values land there) > collection, via `domain::environment::layered`, used by send, cURL copy, URL preview and `rustman-cli`. Multi-pass substitution and a global scope are deferred (D7)
- [x] V2.3 Dynamic variables `{{$guid}}`, `{{$timestamp}}`, `{{$randomInt}}` (offline, local RNG)
- [x] V2.4 Variable enabled flag. `type` and initial vs current value moved to P3.8 (Postman import needs them, not the editor)
- [x] V2.5 Collection variable editor: "Variables…" in a collection's menu opens a dialog built on the shared `kv_table` (`src/ui/layout/dialogs/variables.rs`)
- [x] V2.6 Persist: migration 4 adds `collections.variables_json`; `db_schema.json` and `db_rows.json` goldens blessed

## 1. Backend Architecture
- `ResolvedRequest` build takes a scope stack (`resolved.rs`); `Runner::execute` receives collection variables.

## 2. Database Schema & Flyway Migrations
- Migration 4 in `crates/rustman-store/src/schema.rs` adds `collections.variables_json TEXT NOT NULL DEFAULT '[]'`, a JSON list of rows like request data (D7). `PutCollection` replaces name and variables.

## 3. Frontend Integration Requirements
- `Collection.variables: [{key, value, enabled}]`; editor in collection settings; URL bar expanded-URL preview must use the full scope.

### Exit criteria
- [x] Unit tests for each precedence pair (`environment::tests`), plus send-to-wire and CLI tests
- [x] Golden fixtures blessed deliberately (only the two DB goldens changed; the legacy database case is covered in code by `AUG_2026_SCHEMA` and a pre-variables test, so no `legacy/` file applies; file formats are unchanged because empty variables are not serialized)
- [x] Old DB opens and migrates

---

# Phase P3: Postman v2.1 lossless import/export
Status: IN PROGRESS · Blocks: S4, S5 · Depends on: V2 · Est: 4-5 days

- [x] P3.1 Import collection `variable[]` into collection variables (value as text, `disabled` kept)
- [x] P3.2 Import `event[]` at collection, folder and request level, kept verbatim in the collection's passthrough and written back on export. Not run until J5; the import summary says so (D8)
- [x] P3.3 Folder-level and collection-level `auth` inheritance incl. `noauth`: already applied at import (flattened into each request), so sending is unchanged; export writes each request's effective auth, which Postman treats the same
- [x] P3.4 Preserve unknown fields (`description`, `protocolProfileBehavior`, `response[]` examples, `info` extras, request extras like `proxy`) for export. Not kept: see P3.9
- [x] P3.5 Export v2.1 with variables, kept events and fields, auth, folders; kept entries of a deleted request or folder are not written
- [x] P3.6 Postman environment file import/export: the file picker detects an environment file, and an environment's menu has "Export…". Disabled values are left out with a warning
- [x] P3.7 Fixture round-trip tests: `postman-v2.1-scripted.json` (variables, scripts at every level, saved examples), plus import through the database and export, and copies re-keying their entries
- [ ] P3.8 Variable `type` (default, secret) and separate initial and current values, carried through import and export
- [ ] P3.9 Row-level `description` on headers, params and form fields, and URL path variable values (`:id` with `url.variable`), which import drops today and which Postman applies when sending

## 1. Backend Architecture
- `Collection` gains `passthrough` (`crates/rustman-core/src/domain/passthrough.rs`): unknown `info` and root fields, plus a map of unknown folder and request fields keyed by id. Requests, folders and tabs are untouched (D8).
- Per-level script models and execution order move to J5, which reads the kept `event` entries.

## 2. Database Schema & Flyway Migrations
- Migration 5 adds `collections.passthrough_json TEXT NOT NULL DEFAULT '{}'`. Files written before it, and collections with nothing kept, serialize exactly as before.

## 3. Frontend Integration Requirements
- Import summary lists what was kept but not applied. Environment menu gains "Export…"; the import file picker also accepts environment files.

### Exit criteria
- [ ] G2 met
- [ ] Fuzz test over import still deterministic and panic-free

---

# Phase A4: Auth parity with Postman
Status: NOT STARTED · Blocks: none · Depends on: S1 · Est: 3 days

- [ ] A4.1 Map Postman auth types: noauth, bearer, basic, apikey, jwt (exists)
- [ ] A4.2 Add digest auth, OAuth 2.0 token-in-header (manual token and client-credentials/password grants against user-supplied token URL), AWS Sigv4 (hmac/sha2 already in deps), Hawk and NTLM only if user wants (ask)
- [ ] A4.3 Auth inheritance from folder/collection ("Inherit auth from parent")
- [ ] A4.4 Secrets via `{{variables}}` supported in every auth field

## 1. Backend Architecture
- New variants in `AuthKind`/`Auth<S>` (`model.rs:106,163`); signing in `crates/rustman-http/src/auth.rs`.

## 2. Database Schema & Flyway Migrations
- Auth is serialized in request JSON; add fields with serde defaults, no table change. Golden tests updated.

## 3. Frontend Integration Requirements
- Auth tab selector gains new types plus "Inherit"; fields per type.

### Exit criteria
- [ ] Wire tests assert exact `Authorization` header bytes per type against known vectors

---

# Phase J5: JS engine and `pm.*` shim
Status: NOT STARTED · Blocks: S6 · Depends on: P3, V2 · Est: 7-10 days (largest)

- [ ] J5.0 Spike: embed boa, run a typical Postman script, measure binary size delta, cold start and CPU time against budget D2d
- [ ] J5.11 Cargo feature `js-scripts` gating `rustman-js` (D2c)
- [ ] J5.12 Lazy init and per-collection parsed-script cache (D2b)
- [ ] J5.1 New crate `rustman-js` implementing `ScriptHost` over `boa_engine` (pure Rust, no network)
- [ ] J5.2 Extend `ScriptInput`/`Effect` (`crates/rustman-core/src/script.rs`) for collection/local/global variables, request mutation (url, method, headers, body), response (code, status, headers, body, responseTime, size, cookies)
- [ ] J5.3 `pm.environment`, `pm.collectionVariables`, `pm.variables`, `pm.globals` get/set/unset/has/replaceIn/toObject
- [ ] J5.4 `pm.request` (headers add/upsert/remove, url, body, method), `pm.response` (`json()`, `text()`, `to.have.status`, `code`, `headers`)
- [ ] J5.5 `pm.test(name, fn)`, `pm.expect` (chai-style subset: equal, eql, include, property, a/an, below/above, exist, ok, true/false, null, empty, length), console.log/info/warn/error
- [ ] J5.6 `pm.info`, `pm.cookies` (read), `pm.sendRequest` stays unsupported and warns (needs network; scripted network would break G1)
- [ ] J5.7 `require()` for a small offline allowlist (`crypto-js` subset: MD5/SHA/HMAC/Base64, `atob`/`btoa`, `uuid`, `lodash` only if needed; ask user which)
- [ ] J5.8 Sandbox: instruction/time limit, memory cap, no fs, no network
- [ ] J5.9 Replace `rustman-script` wiring in app and CLI; keep rustman-engine behind a language toggle or remove
- [ ] J5.10 Run hierarchy: collection > folder > request pre-script; test scripts same order after response; `pm.execution.setNextRequest` ignored with warning

## 1. Backend Architecture
- Engine instantiated per run; `pm` object built from `ScriptInput`; effects collected as in the current `Effect` flow so `ScriptsOutcome::apply_to` keeps working.

## 2. Database Schema & Flyway Migrations
- None beyond P3.

## 3. Frontend Integration Requirements
- Script editor language label JavaScript; Tests tab results (pass/fail with assertion message) and Console tab already exist; add per-script timing and error line numbers.

### Exit criteria
- [ ] G3 met on a corpus of real Postman scripts
- [ ] Infinite loop script aborted by limit without freezing UI
- [ ] Documented list of unsupported `pm.*` APIs

---

# Phase C6: cURL generation parity
Status: NOT STARTED · Blocks: none · Depends on: V2 · Est: 1-2 days

- [ ] C6.1 Compare `crates/rustman-formats/src/curl/export` output with Postman's "Code → cURL" on a fixture matrix (methods, JSON/form/multipart/GraphQL bodies, all auth types, query, headers, cookies)
- [ ] C6.2 Fix differences (quoting, `--location`, `--request`, `--header`, `--data-raw`, `--form`)
- [ ] C6.3 Variables resolved with full scope, auth applied, script-set headers included
- [ ] C6.4 Windows cmd and PowerShell quoting variants kept

## 1. Backend Architecture
- `ResolvedRequest` -> curl exporter only; no new I/O.

## 2. Database Schema & Flyway Migrations
- None.

## 3. Frontend Integration Requirements
- Existing Copy as cURL (Ctrl/Cmd+E) unchanged; the "Keep `{{variables}}`" option stays.

### Exit criteria
- [ ] Snapshot tests per matrix row
- [ ] Round trip: export then `curl::parse` equals original request

---

# Phase Q7: Parity test suite and offline verification
Status: NOT STARTED · Blocks: release · Depends on: all · Est: 2-3 days

- [ ] Q7.1 Corpus of real Postman collections (with scripts, vars, auth) as fixtures
- [ ] Q7.2 `cargo test --workspace --all-targets` green
- [ ] Q7.3 Manual smoke on a machine with network disabled
- [ ] Q7.4 Update `CLAUDE.md`, readme, remove stale update/telemetry claims

### Exit criteria
- [ ] All gates G1-G3 met

## Verification

| Claim | Status |
|-------|--------|
| No outbound traffic except user request | not verified |
| Postman v2.1 round-trip lossless | not verified |
| Postman scripts run unchanged | not verified |
| cURL matches Postman | not verified |

Manual smoke checklist:
- [ ] Disable network adapter; launch; import real Postman collection; run request against local server
- [ ] Collection variable changes via script visible on next request
- [ ] Export, re-import into real Postman (on a machine with internet) and diff

## Open questions for user
- Git remote operations: keep (explicit user action) or disable? (S1.5)
- Which auth types beyond current: Digest, OAuth2, AWS Sigv4, Hawk, NTLM? (A4.2)
- Which `require()` libraries must scripts support? (J5.7)
- Encrypt secrets at rest? (S1.7)
- Vendor deps into the repo? (D5)

## Critical files
- `Cargo.toml`
- `crates/rustman-core/src/{script.rs,template.rs,domain/model.rs,domain/collection.rs,domain/group.rs,domain/resolved.rs}`
- `crates/rustman-formats/src/import/postman.rs`, `crates/rustman-formats/src/curl/`
- `crates/rustman-http/src/{auth.rs,transport.rs}`
- `crates/rustman-script/src/lib.rs` (replace or complement with new `rustman-js`)
- `crates/rustman-store/src/schema.rs`
- `crates/rustman-update/` (delete)
- `src/app/request_ops.rs`, `src/app/scripting.rs`, `src/app/update/{updater.rs,app_msg.rs,import.rs}`
- `src/golden_tests.rs`, `tests/fixtures/golden/`

### S1.4 notes
- Vendored sources live in `vendor/rustman-engine` (v0.1.1) and `vendor/iced-code-editor` (v0.3.13 fork), excluded from the workspace. Benches and their `criterion` dev-dependency were dropped from the editor. `Cargo.lock` has no git sources.
- Registry crates still come from the local cargo cache. For a fresh offline machine, run `cargo vendor` once on a connected machine and commit the resulting config (follow-up, not yet done).
