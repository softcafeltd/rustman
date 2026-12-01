# Offline Postman-compatible client (fork of Rustman)

*Living document: update it as work lands. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published, so commits and PRs can cite them (`S1.4`, `P3.9`). To resume, read the dashboard and take the next unblocked phase.*

Last updated: 2026-12-01 · **4 / 7 phases done** (0 in review, 2 in progress, 1 not started)

Next unblocked work: J5 is in progress. Open there: J5.15 (scripts off the UI thread), J5.11 (`js-scripts` feature) and J5.7 (`require()`, waits on the question at the end). C6 is in progress and its comparison with Postman's generator (C6.1) waits on permission to run it, see C6. Q7 starts once J5 and C6 are done.

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|-------|------|--------|--------|------------|
| S1 | Security and network audit, lockdown | DONE | all | none |
| V2 | Collection variables and resolution order | DONE | P3, J5, C6 | S1 |
| P3 | Postman v2.1 lossless import/export (variables, events, auth) | DONE | J5, Q7 | V2 |
| A4 | Auth parity with Postman | DONE | Q7 | S1 |
| J5 | JS engine and `pm.*` shim for pre/post scripts | IN PROGRESS | Q7 | P3, V2 |
| C6 | cURL generation parity | IN PROGRESS | Q7 | V2 |
| Q7 | Parity test suite and offline verification | NOT STARTED | release | all |

Gates (hard stops before release):

| Gate | Condition | Met |
|------|-----------|-----|
| G1 | App makes zero network connections except to user-entered request URLs | Partly: static guard `tests/offline_guard.rs` passes; runtime capture on an offline machine is Q7.3 |
| G2 | Real Postman v2.1 export round-trips with no field loss | Yes for collections, on fixtures: row descriptions, URL path variables and variable types now round-trip. Not yet diffed against a real Postman export (Q7 smoke list). Environment files still lose `type` (reported on import) |
| G3 | Imported Postman scripts run unchanged | Partly: collection, folder and request scripts import, run in order and export, covered by a hand-made fixture and a CLI test. No real-world corpus yet (Q7.1), `require()` is not available (J5.7), and a script that needs a bundled library fails |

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
| `befc41a` | OAuth 2.0 and live auth inheritance; JavaScript scripts on boa, script hierarchy, imported scripts, collection variables in scripts; migration 6; old script engine removed | A4.1-A4.5, J5.0-J5.6, J5.8-J5.14 |

## Context

Goal: own Postman alternative that works without internet, forked from this repo (D1). Needed: send request, auth, collection variables, pre/post scripts, Postman import/export, cURL generation, and a security and data-collection audit.

Rustman already had: request sending (`crates/rustman-http`, `src/app/request_ops.rs`), auth Bearer/Basic/API key/Cookie/JWT (`crates/rustman-core/src/domain/model.rs:106-163`), Postman v2.0/2.1 import and v2.1 export (`crates/rustman-formats/src/import/postman.rs`), cURL import/export (`crates/rustman-formats/src/curl/`), and a SQLite store (`crates/rustman-store`). Its scripting language was its own (`rustman-engine`), not JavaScript; J5 replaced it with JavaScript on boa (D22).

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
| Scripts are Rustman's language, not JavaScript | `crates/rustman-script` (deleted) | Fixed in J5.9 (JavaScript on boa) and J5.13 (imported scripts run) |

## Decisions log

| # | Decision | Rationale | Status |
|---|----------|-----------|--------|
| D1 | Fork this repo, keep all features, remove only non-user network code | User choice | AGREED |
| D2 | Embed pure-Rust JS engine (boa_engine) with a `pm.*` shim | Postman scripts are JS; imports must run unchanged offline | AGREED, the shim is JavaScript rather than Rust (D21) |
| D2a | `pm.*` API (environment, variables, collectionVariables, request, response, test, expect) is native Rust exposed to boa; no bundled JS libraries (chai, lodash, crypto-js). `require()` is a short native allowlist (base64, SHA/HMAC, MD5, uuid) | Keeps binary small and CPU low | AGREED; "native Rust objects" superseded by D21, the allowlist is still open (J5.7) |
| D2b | boa initialises lazily, only when a request with scripts is sent; scripts run off the UI thread; parsed scripts cached per collection | No idle CPU cost | AGREED; lazy init done (J5.12), the cache dropped (D23), off the UI thread not yet (J5.15) |
| D2c | Cargo feature `js-scripts` (default on) compiles the interpreter out; scripts then import/export but do not run | Smaller build option | AGREED |
| D2d | J5.0 spike gates the work: binary growth under 8 MB, typical script under 20 ms; otherwise revisit approach before building the shim | Fail early | AGREED |
| D3 | Fidelity = v2.1 lossless round-trip plus behavioral parity; UI stays Rustman's | User choice | AGREED |
| D4 | Remove self-update and browser-opening at compile level, not just by default | Hard guarantee of no outbound calls | AGREED (done, S1.1, S1.2) |
| D5 | Vendor `rustman-engine` and `iced-code-editor` fork into `vendor/` | Offline builds, supply chain control | AGREED (done, S1.4); `vendor/rustman-engine` was deleted with the old engine (D22) |
| D6 | Schema changes as numbered rusqlite migrations in `crates/rustman-store/src/schema.rs` (`MIGRATIONS`) | Repo convention overrides the Flyway rule; no Flyway in this stack | AGREED |
| D7 | Collection variables stored as a JSON column, not a table; only environment over collection layering for now; scripts read environment values only until J5 adds `pm.collectionVariables` | Matches how requests are stored; scope kept small | AGREED; scripts now read and set collection variables (J5.14) |
| D8 | Postman fields Rustman has no model for are kept in `Collection.passthrough`, keyed by request or folder id, not as fields on requests and folders | Keeps the request, tab, session and git shapes unchanged, so no tab or golden file changes | AGREED |
| D9 | Git remote operations stay as explicit user actions from Source Control | They only contact a remote the user configured, never at boot | AGREED, revisit if compiling them out is wanted |
| D10 | No at-rest encryption of secrets for now | A key beside the database adds little; an OS keyring adds platform dependencies; restrictive file permissions already apply | AGREED, revisit for shared machines |
| D11 | Row descriptions are a `description: String` field on `KeyValue` and `FormField`, skipped on write when empty | Visible and editable in the UI; old files, git JSON and goldens keep their shape | AGREED |
| D12 | URL path variables are a real `SavedRequest.path_variables` list (also on `Request` and the tab), one row per `:name` segment, applied after `{{variable}}` expansion on send, cURL copy and the CLI | Lossless export, and Postman applies them when sending | AGREED |
| D13 | Collection variables are a dedicated `Variable` (key, initial `value`, optional local `current`, `kind` default or secret, `enabled`, `description`). The current value wins when set, is never exported or committed; a secret's initial value is also left out of shared files and git | Matches Postman's initial and current values without more fields on `KeyValue` | AGREED |
| D14 | No new migration for fields that live in a JSON column (`variables_json`, request JSON): the new fields have serde defaults | Old rows open as they were; nothing to rewrite | AGREED; applied in P3.8, P3.9 and the request `oauth2` field, while parent auth needed migration 6 (D19) |
| D15 | Environments stay a name-to-value map: no `type`, no current-value split. A secret-typed value in an imported environment file is kept as plain text and reported | Changing the environment model touches the store, git and the environment editor; not needed for collection round-trips | AGREED, revisit if wanted |
| D16 | Auth types beyond the existing ones: OAuth 2.0 only (manual access token, client credentials and password grants). Digest, AWS Sigv4, Hawk and NTLM are out of scope; an imported Postman block of those types still imports as no auth with a warning | User choice (A4.2) | AGREED |
| D17 | Auth inheritance is live. A request has `AuthType::Inherit`; folders and the collection store their own `AuthSettings` (`Group.auth`, `Collection.auth`). A new folder inherits, a collection defaults to no auth. Resolved at send, cURL copy and in the CLI by `inherited_auth` (nearest folder that doesn't inherit, else the collection) | Postman parity, lossless export, editing a parent propagates | AGREED |
| D18 | OAuth 2.0 settings are one `OAuth2Auth` struct on a request (`SavedRequest.oauth2`, skipped on write when default). Only the access token and header prefix are sent; the grant settings exist to fetch a token on demand ("Get token"), which sends one request to the user-entered token URL with the client secret as HTTP Basic. Nothing is fetched or refreshed automatically | Keeps G1: the only outbound call is one the user asks for | AGREED |
| D19 | Parent auth lives in `collections.auth_json` and `groups.auth_json` (migration 6, empty means default), is written to git files only when not default, and its secrets are blanked in shared files and restored from local values (`keep_local_auth`) | Same rules as request secrets (D10) | AGREED |
| D20 | Scripts run on a dedicated worker thread per run with a loop-iteration limit (J5.0: boa has no wall-clock or memory cap); a run that overruns a wall-clock deadline is abandoned and reported as timed out, never awaited on the UI thread | Terminates runaway scripts without freezing the UI | AGREED |
| D21 | The `pm` object and `expect` are a small first-party JavaScript prelude (`crates/rustman-js/src/prelude.js`) run in each context, over plain JSON in and an effects list out, instead of native Rust objects as D2a said. No third-party library is bundled | Far less glue, chai-style chaining reads naturally in JS, and the J5.0 budget leaves room (a fresh context plus prelude and script ran in about 2 ms in debug) | AGREED, supersedes the "native Rust" part of D2a |
| D22 | Scripts are JavaScript only. Rustman's own script language is removed, not kept behind a toggle; scripts saved in it stop working | User choice (J5.9) | AGREED |
| D23 | No per-collection parsed-script cache | A fresh context plus prelude and script measured about 2 ms against a 20 ms budget (J5.0), so a cache adds state for no visible gain | AGREED |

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
- Vendored sources lived in `vendor/rustman-engine` (v0.1.1, deleted in J5.9) and live in `vendor/iced-code-editor` (v0.3.13 fork), excluded from the workspace. Benches and the `criterion` dev-dependency were dropped from the editor.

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
- [x] P3.3 Folder-level and collection-level `auth` inheritance incl. `noauth`: flattened into each request at import. Superseded by A4.3, which keeps inheritance live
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
Status: DONE · Blocks: Q7 · Depends on: S1 · Est: 3 days

- [x] A4.1 Map Postman auth types: noauth, bearer, basic, apikey, jwt (existing) and oauth2 (new) import and export; `inherit` or a missing block means inherit
- [x] A4.2 OAuth 2.0 (D16, D18): access token sent under a configurable header prefix, plus "Get token" for the client credentials and password grants against a user-entered token URL. A Postman grant needing a browser imports as its access token only, with a warning; a token sent in the query is not representable and imports as no auth, with a warning. Digest, AWS Sigv4, Hawk and NTLM are out of scope
- [x] A4.3 Live inheritance (D17): "Inherit from parent" on requests and folders, folder and collection auth edited from "Auth…" in their menu, import and export keep it (an inheriting request has no `auth` block; folder and collection `auth` blocks are written)
- [x] A4.4 `{{variables}}` work in every auth field, including OAuth 2.0 and inherited auth, since both go through `ResolvedRequest`
- [x] A4.5 Parent auth in the store, git files and secret handling (D19)

## 1. Backend Architecture
- `crates/rustman-core/src/domain/oauth2.rs`: `OAuth2Auth`, `OAuth2Grant`, `OAuth2Field`, `token_request` (builds the token call as a `ResolvedRequest`) and `parse_token_response`. `Auth::OAuth2 { prefix, token }` in `model.rs`; `AuthKind` and `AuthType` gain `OAuth2` and `Inherit`.
- `AuthSettings` is serializable and now also the stored shape of `Collection.auth` and `Group.auth`; `domain::group::inherited_auth` walks up the folders. `SavedRequest::auth_settings` and `apply_auth` convert between it and the flat request fields.
- `crates/rustman-http/src/auth.rs` writes `Authorization: <prefix> <token>`; the app sends the token call through the same `Runner` (`request_ops::TokenCall`).
- `rustman-cli` resolves inherited auth per request.

## 2. Database Schema & Flyway Migrations
- Migration 6 (`inherited_auth` in `crates/rustman-store/src/schema.rs`): `collections.auth_json` and `groups.auth_json`, `TEXT NOT NULL DEFAULT ''`. New `Change::SetGroupAuth`; `PutCollection` also writes the collection's auth. Request auth stays in the request JSON (`oauth2` has a serde default).
- Goldens blessed deliberately: `oauth2` in the full request, two new request variants (OAuth 2.0 and inherit), `auth_json` columns. The format change is additive, so the existing `legacy/` fixtures still load; the legacy-secrets test now expects no OAuth 2.0 settings in that old file.

## 3. Frontend Integration Requirements
- Request Auth tab: "Inherit from parent" and "OAuth 2.0" in the type list; OAuth 2.0 shows grant, token URL, client ID and secret, scope, username and password as the grant needs, access token, header prefix, "Get token" and its status.
- Collection and folder menus: "Auth…" opens a dialog with the same types (a collection can't inherit; Cookie is not offered, Postman has no cookie auth) and its own "Get token".

### Exit criteria
- [x] Wire tests assert exact `Authorization` header bytes per type against known vectors (Bearer, Basic `Ym9iOnB3`, OAuth 2.0 under each prefix, Cookie, API key; JWT is time-based and covered by its own tests)
- [x] Postman round trip keeps request, folder and collection auth; fuzz tests still deterministic and panic-free
- [x] CLI and app send the inherited auth

Not checked by eye: the Auth tab's OAuth 2.0 and Inherit views and the Auth dialog's layout (tests confirm they build and their messages work). Not tested against a real token endpoint: the token call is covered by unit tests of the request and the response parser, and by the shared send path.

---

# Phase J5: JS engine and `pm.*` shim
Status: IN PROGRESS · Blocks: Q7 · Depends on: P3, V2 · Est: 7-10 days (largest)

- [x] J5.0 Spike: embed boa, run a typical Postman script, measure binary size delta, cold start and CPU time against budget D2d. Result (scratch crate, `boa_engine` 0.22, release with LTO, `panic = "abort"`, strip, like the app profile): a whole binary of 5.1 MB at `opt-level = "s"` (7.7 MB at 3), so the growth is under the 8 MB budget at the app's `opt-level = 'z'`. A fresh context plus a script that parses JSON, maps, filters, reduces and calls a native function takes 1.5 ms median (3.4 ms worst of 50), against the 20 ms budget. A `while (true)` loop stops with an error at the 1,000,000-iteration limit after about 110 ms. Limits found: boa has loop-iteration and recursion limits but no wall-clock or memory cap, and a `Context` is not `Send`, so each run needs a thread of its own (D20)
- [x] J5.1 New crate `rustman-js` implementing `ScriptHost` over `boa_engine` 0.22 (pure Rust, no network). `JsHost` is a unit struct; the phase is read from whether a response is present. One worker thread and one fresh boa context per script run
- [x] J5.2 Extend `ScriptInput` and `Effect` (`crates/rustman-core/src/script.rs`): input gains method, request headers, collection variables, and the response's reason, time and headers; effects gain unset environment, set and unset collection variable, set URL, set method, remove header. `ScriptsOutcome` applies them. Not carried: response cookies, response size beyond the body length
- [x] J5.3 `pm.environment`, `pm.collectionVariables`, `pm.variables`, `pm.globals`: get, set, unset, has, replaceIn, toObject, clear. `pm.globals` and `pm.variables` last for one script run (no global scope, D7)
- [x] J5.4 `pm.request` (headers add, upsert and remove, url, body.raw, method), `pm.response` (`json()`, `text()`, `code`, `status`, `headers`, `responseTime`, `to.have.status`, `header`, `body`, `jsonBody`, `to.be.ok` and the other status checks)
- [x] J5.5 `pm.test(name, fn)`, `pm.expect` (chai-style subset: equal, eql, deep, include, contain, property, keys, members, oneOf, satisfy, closeTo, a and an, below, above, least, most, within, exist, ok, true, false, null, undefined, NaN, empty, length, lengthOf, match, string, not), `console.log`, `info`, `warn`, `error`, `debug`. A failed assertion's message goes to the console as `Test "name" failed: ...`, because `TestResult` has no message field
- [x] J5.6 `pm.info`, `pm.cookies` (read); the legacy `postman.*`, `tests[...]`, `responseBody` and `responseCode`; `pm.sendRequest` stays unsupported and warns (scripted network would break G1); `btoa` and `atob`
- [ ] J5.7 `require()` for a small offline allowlist (base64, SHA/HMAC, MD5, uuid; others only if wanted, open question). Until then `require()` throws "not supported"
- [x] J5.8 Sandbox: loop-iteration limit (5,000,000), recursion limit (256), 15 s wall-clock deadline with the worker abandoned, no fs and no network (no host functions are registered). No memory cap: boa has none (D20)
- [x] J5.9 Replace `rustman-script` wiring in app and CLI (D22): the app and `rustman-cli` use `JsHost`; `crates/rustman-script` and `vendor/rustman-engine` are deleted; `cargo deny check` passes with boa in the tree. Tests that used the old language are converted to `pm.*`
- [x] J5.10 Run hierarchy: global, then collection, then folders outermost first, then the request's pre-request script; test scripts in the same order after the response (`ScriptChain`, `script_chain::build_chain`); each script runs on its own and errors name it (`Folder "X" pre-request script error: ...`); `pm.execution.setNextRequest` is ignored with a warning
- [ ] J5.11 Cargo feature `js-scripts` gating `rustman-js` (D2c)
- [x] J5.12 Lazy init (D2b): a boa context exists only while a non-blank script runs. No parsed-script cache (D23)
- [x] J5.13 A request's `event` scripts move into its own pre-request and test script fields on import (edited in the existing Script tabs) and are written back as `event` blocks on export; events of other kinds and disabled ones stay in the kept fields. Collection and folder scripts stay in `Collection.passthrough` and run from there (no editor for them yet). The "scripts are not run" import warning is gone
- [x] J5.14 Give scripts the collection's variables (`ScriptInput.collection_vars`) and apply `ScriptsOutcome.collection_vars` to the collection's current values (D13), so `pm.collectionVariables` works in the app and the CLI. In the CLI a variable a pre-request script sets reaches the following requests, not the request that set it; the app applies it at once
- [ ] J5.15 Run scripts off the UI thread: `prepare` and `run_tests` still run in the reducer (`request_ops::send_request`, `AppMsg::HttpResponse`), so a heavy script holds the window for as long as it runs, bounded by the iteration limit (under a second for a plain loop)

## 1. Backend Architecture
- `crates/rustman-js`: `JsHost::run` builds the input as JSON, starts a worker thread (16 MB stack) with a fresh boa context, evaluates `prelude.js` (defines `pm`, `expect`, `console`, the legacy globals and `btoa` and `atob`, and records effects), then the user's script as its own source so line numbers stay right, then reads the effects back as JSON (D21). The caller waits at most 15 s.
- `crates/rustman-core`: `script.rs` holds `ScriptInput`, `Effect`, `ScriptChain` and `ScriptsOutcome`; `script_chain.rs` reads Postman `event` blocks and builds a chain from the global script, collection, and folders; `Runner::run` takes the pre-request and test chains.
- `rustman-formats` postman.rs moves a request's scripts between `event` blocks and its script fields; the app (`AppState::script_chain`, `scripting::save_collection_changes`) and `rustman-cli` build chains and apply collection-variable changes.

## 2. Database Schema & Flyway Migrations
- None. Request scripts use the existing `pre_request_script` and `test_script` fields; collection and folder scripts stay in `collections.passthrough_json` (migration 5).

## 3. Frontend Integration Requirements
- No new screens. Imported request scripts appear in the existing Pre-request and Test script editors; results use the existing Tests and Console views.
- Still to do: label the script editors JavaScript, show per-script timing and error line numbers, and an editor for collection and folder scripts.

### Unsupported (J5 exit criterion)
Not available in scripts: `pm.sendRequest` (warns, calls its callback with an error), `pm.execution.setNextRequest` and `skipRequest`, `postman.setNextRequest` (warn, ignored), `require()` (throws), `pm.response.to.have.jsonSchema`, `pm.iterationData`, `pm.vault`, `pm.visualizer`, cookie writes (`pm.cookies` reads only), `setTimeout`, `Buffer`, `TextEncoder`, `URL`, `URLSearchParams`, `Intl`, `structuredClone`, and the libraries Postman bundles (`CryptoJS`, lodash `_`, `moment`, `uuid`, `cheerio`, `xml2js`, `tv4`, `ajv`). `pm.globals` and `pm.variables` last for one script run.

### Exit criteria
- [ ] G3 met on a corpus of real Postman scripts (a hand-made fixture with collection, folder and request scripts round trips and runs; no real-world corpus yet, Q7.1)
- [ ] Infinite-loop script aborted by the limit without freezing the UI (the limit stops it, but the window is held meanwhile: J5.15)
- [x] Documented list of unsupported `pm.*` APIs

Tests: 15 in `crates/rustman-js/tests/pm.rs` (the `pm` API, assertions, limits, timing), 3 in `script_chain.rs`, 1 in `variable.rs`, the Postman round trip of `postman-v2.1-scripted.json`, and `an_imported_collection_runs_its_collection_folder_and_request_scripts_in_order` in `crates/rustman-cli/tests/cli.rs`.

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
- [ ] Q7.4 Update `CLAUDE.md`, `readme.md`, `docs/DEVELOPMENT.md`: remove the updater, `self-update` feature, update-check and git-tag claims (the About page text is already updated); replace the `rustman-engine` and `rustman-script` descriptions with `rustman-js` and the JavaScript scripting, and drop the vendored-engine pin notes; mention OAuth 2.0, auth inheritance and the script hierarchy
- [ ] Q7.5 `cargo vendor` of registry crates (boa and its dependencies included), committed with its cargo config, so a fresh offline machine can build
- [ ] Q7.6 Clean the two `APP_ID` and similar warnings if still present, and decide whether to put the app package under `[workspace.lints]`

### Exit criteria
- [ ] All gates G1 to G3 met

## Verification

| Claim | Status |
|-------|--------|
| No outbound traffic except user request | Static guard passes; runtime capture not done (Q7.3) |
| Postman v2.1 round-trip lossless | Passes on fixtures for variables (with type), scripts, row descriptions, path variables, examples; not yet diffed against a real Postman export; environment `type` not carried (D15) |
| Postman scripts run unchanged | Collection, folder and request scripts run in order from an imported file (hand-made fixture, CLI test); no real-world corpus, no `require()` (J5.7, Q7.1) |
| Scripts stay bounded | Loop and recursion limits and a 15 s deadline tested; runs still hold the UI thread (J5.15) |
| Auth types and inheritance round trip | Passes on fixtures and fuzz; not yet diffed against a real Postman export (Q7 smoke list) |
| cURL matches Postman | Not started (C6) |
| Dependency advisories | `cargo audit` shows 2 ignored build-time-only items; `cargo deny check` passes |
| Old databases upgrade | Tested for migrations 4, 5 and 6 |

Manual smoke checklist:
- [ ] Disable the network adapter; launch; import a real Postman collection; run a request against a local server
- [ ] Open a collection's Variables dialog, add a variable, send a request that uses it
- [ ] Import a Postman environment file, export it again, and import it a second time
- [ ] Set a collection's Auth… to a bearer token, send a request that inherits it, then override it on a folder and on one request
- [ ] Set a request to OAuth 2.0 with client credentials against a local token endpoint, press Get token, send
- [ ] A collection variable changed by a script is visible on the next request
- [ ] Import a collection with collection, folder and request scripts; send a request and read the Tests and Console views
- [ ] A script with `while (true) {}` ends with an error and the window recovers
- [ ] Export, re-import into real Postman (on a machine with internet) and diff

## Open questions for user
- Which `require()` libraries must scripts support? (J5.7) Postman bundles `crypto-js`, lodash, moment, uuid and more; each one needs native code here, so the list should be only what you use

Answered: auth types are OAuth 2.0 only (D16), inheritance is live (D17), scripts are JavaScript only (D22), git remote operations kept (D9), secrets stay unencrypted (D10), dependencies vendored (D5).

## Critical files
- `Cargo.toml`, `deny.toml`, `tests/offline_guard.rs`
- `vendor/iced-code-editor`
- `crates/rustman-core/src/{script.rs,script_chain.rs,template.rs,dynamic.rs,domain/model.rs,domain/collection.rs,domain/environment.rs,domain/passthrough.rs,domain/group.rs,domain/resolved.rs}`
- `crates/rustman-formats/src/import/{postman.rs,postman_environment.rs}`, `crates/rustman-formats/src/curl/`
- `crates/rustman-core/src/domain/{oauth2.rs,group.rs}`, `crates/rustman-git/src/vcs/secrets.rs`
- `crates/rustman-http/src/{auth.rs,transport.rs}`
- `crates/rustman-js/src/{lib.rs,prelude.js}`, `crates/rustman-js/tests/pm.rs`
- `crates/rustman-store/src/{schema.rs,collections.rs}`
- `crates/rustman-cli/src/main.rs`
- `src/app/{request_ops.rs,scripting.rs,tree.rs}` (`script_chain`, `with_inherited_auth`, token fetch), `src/app/update/{import.rs,import/clash.rs,sidebar/variables_dialog.rs}`
- `src/ui/layout/dialogs/{variables.rs,auth.rs}`, `src/app/update/sidebar/auth_dialog.rs`, `src/ui/request/auth.rs`
- `src/ui/layout/dialogs/variables.rs`, `src/ui/sidebar/environments/mod.rs`
- `src/golden_tests.rs`, `tests/fixtures/golden/`, `crates/rustman-formats/tests/fixtures/`
- `docs/SECURITY_AUDIT.md`
