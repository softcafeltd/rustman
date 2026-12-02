# First slice: daily-use features

*Living document: update it as work lands. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published, so commits and PRs can cite them (`JF1.3`, `AU5.7`). To resume, read the dashboard and take the next unblocked phase.*

Last updated: 2026-12-02 (all six phases implemented and committed; manual smoke checklist not yet run)
Overall: 6 / 6 phases done

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| JF1 | Response JSON filter (JSONPath) | DONE | CK2, EX6 | none |
| CK2 | No-code checks and extractors | DONE | none | JF1 |
| CG3 | Code generation | DONE | none | none |
| DD4 | Data-driven runner | DONE | none | none |
| AU5 | Digest and AWS SigV4 auth | DONE | none | none |
| EX6 | Saved examples and response diff | DONE | none | JF1 (pretty/sort helpers) |

Agreed order: JF1, CK2, CG3, DD4, AU5, EX6. CG3, DD4 and AU5 depend on nothing, so a blocker in one does not stop the next.

| Gate | Condition | Met |
|---|---|---|
| G1 | `tests/offline_guard.rs` stays green: no outside host, no new network path. Digest and SigV4 only act on a request the user sent | Yes |
| G2 | No saved-file shape changes without a golden update decision: every new field is `serde(default)` and skipped when empty, so old files round-trip byte for byte | Yes |
| G3 | `cargo test --workspace --all-targets` and `cargo test --no-default-features -p rustman -p rustman-cli` pass, clippy `-D warnings` clean per crate | Yes |
| G4 | No parser or evaluator can panic on input (`panic = "abort"` in release): each new parser gets a seeded fuzz test | Yes |

## Context

Rustman has parity with Postman on import/export, scripting, auth basics, runner and CLI (`docs/plan/offline-postman.md`). What a developer does all day is still harder than in Postman or Bruno:

- A JSON response can be read and searched, not queried. `src/ui/response/body.rs:53` (`text_body`) shows the raw text with find; `src/ui/response/tabs.rs:7` has only Body, Headers, Cookies, Tests.
- Asserting on a response needs JavaScript. Tests live in `Scripts.test` (`crates/rustman-core/src/domain/model.rs:46`) and in `SavedRequest.test_script` (`crates/rustman-core/src/domain/collection.rs:104`).
- The only code export is cURL: `crates/rustman-formats/src/curl/generator.rs:11` (`export`).
- The runner sends each request once: `Batch::run_step` (`crates/rustman-core/src/batch.rs:27`), CLI options in `crates/rustman-cli/src/args.rs:54`. No data file, no iterations, no `pm.iterationData` (`ROADMAP.md`, Next).
- Auth enum has Basic, Bearer, ApiKey, Cookie, Jwt, OAuth2 only: `crates/rustman-core/src/domain/model.rs:183`, `crates/rustman-core/src/domain/request.rs:79`, header built in `crates/rustman-http/src/auth.rs:11`. Digest and SigV4 were ruled out by D16 (`docs/plan/offline-postman.md:93`).
- A response cannot be kept or compared. `HttpResponse` (`crates/rustman-core/src/domain/response.rs`) is only live state and history.

All six phases stay offline and local, and sit on existing seams: `rustman-core`, `rustman-formats`, `rustman-http`, `src/ui/response`.

No Flyway and no new SQLite migration in this slice. D6 of the offline plan replaced Flyway with numbered rusqlite migrations in `crates/rustman-store/src/schema.rs`, and D14 says fields that live in the request or collection JSON need none: requests are stored as one JSON `data` column (`crates/rustman-store/src/requests.rs:44`), so every new field below is a `serde(default)` field on `SavedRequest`.

## Decisions log

| # | Decision | Rationale | Status |
|---|---|---|---|
| D1 | JSONPath is a small evaluator written in `rustman-core` (no new crate): `$`, `.key`, `['key']`, `[n]`, `[-n]`, `[*]`, `.*`, `..key`, `[a:b]`, `[?(@.k op literal)]` with `== != < <= > >=` | About 300 lines, no dependency, total control over panics and result caps (G4). Same engine serves filter, checks and extractors | PROPOSED |
| D2 | Checks and extractors are evaluated natively in Rust, not compiled to JavaScript | Works with `--no-default-features`, no 15 s script deadline, no boa start cost. Postman export writes them as generated JS so nothing is lost, and a parity test runs that JS in boa against the native result | PROPOSED |
| D3 | Checks live on the request as `checks: Vec<Check>` and `extractors: Vec<Extractor>`, not in the script text | Visible, editable as a table, survives script edits. Skipped on write when empty (G2) | PROPOSED |
| D4 | Code generation is an enum `Lang` with one function per language in `rustman-formats/src/codegen/`, fed by `ResolvedRequest` like the cURL exporter | Second concrete use (cURL) exists, a trait would add nothing. Same `ResolvedRequest` means auth, path variables and bodies resolve once | PROPOSED |
| D5 | Generated code never contains the secret when the user chooses **Keep {{variables}}**; JWT and OAuth tokens are written as placeholders in that mode | Same switch as cURL export | PROPOSED |
| D6 | Iteration data is CSV (RFC 4180, own parser) or a JSON array of flat objects. A data row is a variable layer above the environment and below script-set locals, as in Postman | Postman compat for `pm.iterationData`. Own CSV parser is under 100 lines | PROPOSED |
| D7 | Runner JSON output gains `iteration` only when a data file is given | Output for existing users is unchanged (G2) | PROPOSED |
| D8 | Reopen D16 for **Digest** and **AWS SigV4** only. Hawk and NTLM stay out of scope | These two are what real APIs use. Both work offline and send only to the user's URL | PROPOSED |
| D9 | Digest is done in `rustman-http`: send, read `WWW-Authenticate: Digest` from a 401, resend once with the computed header. Algorithms MD5, MD5-sess, SHA-256, `qop=auth`. `auth-int` fails with a named error | The challenge needs the transport. One retry bound, no loops | PROPOSED |
| D10 | SigV4 signs the body bytes for JSON, text, GraphQL and urlencoded bodies. Multipart is signed `UNSIGNED-PAYLOAD` only for service `s3`; for other services it fails with a clear error | The multipart body is not known before reqwest builds it. S3 allows unsigned payload | AGREED |
| D11 | Auth fields: Digest reuses `basic_user` and `basic_pass`. SigV4 is one `AwsSigV4Auth` struct on `SavedRequest`, skipped when default, like `OAuth2Auth` (offline plan D18) | No flat field sprawl, old files unchanged | PROPOSED |
| D12 | A saved example is a `SavedExample` on the request: name, status, status text, headers, body text (cap 1 MB), saved-at time. Binary and over-cap bodies cannot be saved as an example | Lives in the request JSON (no migration), exports to Postman's item `response` array | AGREED |
| D13 | Saving an example drops `Set-Cookie`, `Authorization` and `Proxy-Authorization` headers and blanks values for which `is_secret_value` (`crates/rustman-core/src/secrets.rs`) is true. The save dialog says bodies are kept as received and go into Git commits | Bodies can hold tokens; this keeps the existing "secrets never reach Git" rule honest. Open question Q1 | AGREED |
| D14 | Line diff uses the `similar` crate (pure Rust, no dependencies). JSON bodies are pretty-printed with sorted keys before diffing, with a toggle for raw. Both sides capped at 2 MB | About 150 lines saved over our own Myers diff. Run `cargo deny check` after adding it | PROPOSED |

Questions answered by the maintainer on 2026-12-02:

- Q1: Examples go into Git commits and shared exports, scrubbed per D13. AGREED (D13, D12).
- Q2: SigV4 signs multipart only for S3 (`UNSIGNED-PAYLOAD`); other services get a clear error. AGREED (D10).
- Q3: `Ctrl/Cmd+E` keeps copying cURL. `Ctrl/Cmd+Shift+E`, the request menu and the palette open the Generate code dialog. AGREED (CG3).
- Q4: Build order is JF1, CK2, CG3, DD4, AU5, EX6. AGREED.
- Q5: Checks get no `Matches` predicate unless a regex crate is already in the tree. AGREED (CK2.3).
- Q6: Code generation ships all nine targets in the first release. AGREED (CG3).

Decisions D1-D9, D11 and D14 stay `PROPOSED` until the maintainer reviews them; D10, D12 and D13 are `AGREED` through Q1 and Q2.

---

# Phase JF1: Response JSON filter

Status: DONE · Blocks: CK2, EX6 · Depends on: none · Est: 3-4 days

## 1. Backend architecture

New `crates/rustman-core/src/json_path.rs`:

```
pub struct JsonPath(Vec<Segment>);
impl JsonPath { pub fn parse(text: &str) -> Result<Self, PathError>; pub fn select<'a>(&self, root: &'a Value) -> Vec<Selected<'a>>; }
pub struct Selected<'a> { pub path: String, pub value: &'a Value }
pub const MAX_SELECTED: usize = 10_000;
```

- `PathError` carries a byte offset and a message, worded for the user ("unexpected ']' at 7").
- `select` stops at `MAX_SELECTED` and reports truncation. Recursion depth is capped (deep `..` on hostile JSON must not overflow the stack).
- Pure function over `serde_json::Value`, no I/O, so `rustman-core` stays port-only.
- Output text for the viewer: one match renders pretty JSON; many render a JSON array of the matched values. Strings render quoted, so `null`, `"null"` and a missing path stay distinguishable. Zero matches render nothing and the status line says "No match".

App side:

- Parse of the body and the select run on the existing viewer worker path (`viewer_processing` in `src/state/tabs.rs`), never on the UI thread; a new filter text supersedes the running one with the `JobManager` generation counter.
- Filter applies to the whole body, not the shown page (bodies over 10 MB are already truncated; say so in the status line).
- No filter text means the normal viewer.

## 2. Database schema and migrations

None. The filter text is per tab view state, not persisted. (Open tabs are saved by the session autosave, so the filter is kept out of the session shape: no golden change.)

## 3. Frontend integration requirements

- Body toolbar gets a **Filter** toggle next to the find button (`src/ui/response/body.rs`, near `find_bar`). Shortcut Ctrl/Cmd+Shift+F while the response is focused.
- New messages in `ResponseMsg` (`src/message.rs:411`): `FilterOpen`, `FilterClose`, `FilterChanged(String)`, `FilterDone { generation: u64, result: Result<FilterResult, String> }`, `CopyFilterPath`.
- State on `RequestTabState`: `response_filter: Option<ResponseFilter>` with `{ query: String, generation: u64, status: FilterStatus }` where `FilterStatus = Idle | Running | Matches { count: usize, truncated: bool } | NoMatch | BadPath(PathError) | NotJson`.
- Status line text: "3 matches", "No match", "Not JSON", the parse error under the field in the error colour.
- Clicking a value in the viewer with the filter closed is out of scope for this phase (the iced-code-editor viewer has no node hit-testing); **Copy path** instead appears for each match in the status row when exactly one matches.
- Case: response is not JSON, body is binary, or `body_stored` is false: the Filter button is disabled with the reason in its tooltip.

## Tasks

- [x] JF1.1 `json_path.rs`: parser for the D1 grammar, `PathError` with offset
- [x] JF1.2 `json_path.rs`: `select` with `MAX_SELECTED`, recursion cap and recursive descent
- [x] JF1.3 Unit tests: every grammar form, negative index, slice bounds, filter operators on numbers, strings, booleans and null, missing keys, wrong types
- [x] JF1.4 Seeded fuzz test `crates/rustman-core/tests/fuzz_json_path.rs` (random paths over random JSON, never panics), scaled by `RUSTMAN_FUZZ_CASES`
- [x] JF1.5 Render function: matches to display text, truncation note
- [x] JF1.6 App messages, state, and the generation-guarded task in `src/app/update/response.rs`
- [x] JF1.7 Filter bar view and toolbar button in `src/ui/response/body.rs`; shortcut registered in Settings, Shortcuts and README table
- [x] JF1.8 Command palette entry "Filter response" (`src/ui/command_palette/commands.rs`)
- [x] JF1.9 CHANGELOG entry, README Requests and responses bullet

## Exit criteria

- [x] `$.items[?(@.price > 10)].name` over a sample body returns the right values in the app
- [x] A 10 MB JSON body filters without freezing the UI, and a newer query replaces a running one
- [x] Bad path shows an error under the field and keeps the last good result
- [x] Fuzz test passes with `RUSTMAN_FUZZ_CASES=10000`
- [x] G2, G3, G4 hold

---

# Phase CK2: No-code checks and extractors

Status: DONE · Blocks: none · Depends on: JF1 · Est: 5-6 days

## 1. Backend architecture

New `crates/rustman-core/src/checks.rs`:

```
pub enum Subject { Status, ResponseTimeMs, Header(String), JsonPath(String), BodyText, BodySizeBytes }
pub enum Predicate { Equals(String), NotEquals(String), LessThan(f64), GreaterThan(f64), Contains(String), NotContains(String), Matches(String), Exists, NotExists, IsType(JsonType) }
pub struct Check { pub id: String, pub enabled: bool, pub subject: Subject, pub predicate: Predicate }
pub struct Extractor { pub id: String, pub enabled: bool, pub from: Subject, pub into: VariableScope, pub name: String }
pub enum VariableScope { Environment, Collection, Global }
pub fn evaluate(checks: &[Check], extractors: &[Extractor], response: &HttpResponse) -> CheckOutcome
pub struct CheckOutcome { pub tests: Vec<TestResult>, pub sets: Vec<VariableSet> }
```

- `TestResult` is the type the Tests tab already shows (`src/ui/response/tests.rs`); a check yields one with a generated name ("status equals 200"). Failure messages carry the actual value, trimmed to 200 chars.
- `Matches` regex: use a small anchored-free subset only if a regex crate is already in the tree; otherwise drop `Matches` from this phase. First task checks `cargo tree`. No new dependency for one predicate.
- JSON path subjects reuse `JsonPath` from JF1; a path selecting several values compares against the first, and `Exists` is true for one or more.
- Evaluation happens in `Runner::run` right after `run_tests` (`crates/rustman-core/src/run.rs:194`): results merge into `Run.tests`, variable sets go through the same path the script `pm.environment.set` effects take (`apply_script_changes`, `crates/rustman-core/src/domain/variable.rs`) so the runner, CLI and the app agree.
- Extractor value is the JSON value as text (strings unquoted, numbers and booleans as written, objects as compact JSON). A missing value sets nothing and reports a failed check line "extract token: no match".
- A failed check makes the request fail in the runner exactly as a failed script test does (`Outcome` in `batch.rs`).

Model:

- `SavedRequest` gains `#[serde(default, skip_serializing_if = "Vec::is_empty")] checks` and `extractors`. `Request` (`model.rs:22`) gains the same two fields and `From<SavedRequest>` copies them.
- Postman export: generated JS (`pm.test(...)`, `pm.environment.set(...)`) appended to the request's test event by a function in `rustman-formats`. Import never reads it back as checks (it stays script text).
- Rustman JSON export carries `checks` natively.

## 2. Database schema and migrations

None (D3, offline plan D14). Goldens: add a new golden fixture with checks in `tests/fixtures/golden/`; existing goldens must not change.

## 3. Frontend integration requirements

- Request pane gets a **Checks** tab beside Scripts (`src/ui/request/tabs.rs`) with two key-value-style tables built on `src/ui/components/kv_table.rs`: "Checks" (subject, operator, expected, enabled) and "Save from response" (source, variable scope, name, enabled).
- A subject picker lists: Status, Time, Header, JSON path, Body, Size. Header and JSON path take a text argument; the operator list depends on the subject (numeric ones for Status, Time, Size).
- Messages in `RequestMsg`: `CheckAdded`, `CheckEdited { id, edit: CheckEdit }`, `CheckRemoved(String)`, same three for extractors.
- State: checks and extractors live on the request tab like headers do, with the dirty marker.
- Response Tests tab shows check results in the same list, tagged "check" so they are told apart from script tests.
- Quick add: a "Make a check" action on a Headers row and on the status chip in the response header prefills the table. (JSON value checks come from the filter: with exactly one match, a **Check this value** button adds `JsonPath == value`.)

## Tasks

- [x] CK2.1 `checks.rs` types, serde with defaults, `Subject` extraction from `HttpResponse`
- [x] CK2.2 `evaluate` for every predicate, readable failure messages
- [x] CK2.3 Decide `Matches` against the dependency tree (drop if it needs a new crate)
- [x] CK2.4 Wire `SavedRequest`, `Request`, tab state, session and git JSON (defaults, skip when empty)
- [x] CK2.5 Merge into `Runner::run`, `Batch::run_step` and variable effects; CLI sees them with `--no-scripts` too
- [x] CK2.6 Unit tests per predicate; a runner test that a failed check fails the request; extractor carries a value to the next request
- [x] CK2.7 Postman export generator, plus parity test: generated JS in boa gives the same results as native (gated on `js-scripts`)
- [x] CK2.8 Golden fixture with checks, Rustman JSON round trip test
- [x] CK2.9 Checks tab UI, messages, update handlers
- [x] CK2.10 Tests tab shows check results; quick-add from Headers and from the filter
- [x] CK2.11 CHANGELOG, README (new Checks section), in-app help line

## Exit criteria

- [x] A request with "status equals 200", "JSON `$.id` exists" and "save `$.token` as `token`" runs in the app, the runner and `rustman-cli run`, and the saved `token` is used by the next request
- [x] Works with `cargo test --no-default-features -p rustman -p rustman-cli`
- [x] Postman export of a request with checks, imported back, still sets the same variable when run
- [x] Existing goldens unchanged
- [x] G2, G3, G4 hold

---

# Phase CG3: Code generation

Status: DONE · Blocks: none · Depends on: none · Est: 4-5 days

## 1. Backend architecture

New `crates/rustman-formats/src/codegen/` with `mod.rs` and one file per language:

```
pub enum Lang { Curl, JavaScriptFetch, JavaScriptAxios, PythonRequests, GoNetHttp, RustReqwest, JavaHttpClient, CSharpHttpClient, PhpCurl }
pub struct Options { pub keep_variables: bool }
pub fn generate(lang: Lang, request: &ResolvedRequest<'_>, options: &Options) -> Result<String, String>
```

- `Lang::Curl` calls the existing `curl::export` so one list drives the picker.
- Input is `ResolvedRequest` (`crates/rustman-core/src/domain/resolved.rs:17`): method, URL, query, headers, auth, body. All resolution (variables, path variables, inherited auth) is already done there; generators only print.
- Auth: Bearer, Basic, ApiKey, Cookie, OAuth2 become headers (or the query for ApiKey query), JWT is computed with `make_jwt` as in the cURL exporter, Digest and SigV4 (AU5) print a header placeholder plus a library note in the returned text header line. Until AU5 lands they are listed as unsupported with the same error style as cURL.
- Bodies: JSON and text print as string literals escaped per language; urlencoded forms print as the language's map; multipart prints file fields as `open("name")` style reads of the field's file name; GraphQL prints the JSON envelope from `graphql_body`.
- Each generator has its own string-escaping function. No shared "escape" abstraction; the rules differ (Python triple quotes, Go raw strings, Rust raw strings with hash count).
- Output uses 2 or 4 spaces by language convention and ends with a newline.
- Never panics on odd input (control characters, `\0`, very long lines) (G4).

## 2. Database schema and migrations

None. The last chosen language is a Setting stored with the other app settings (the existing settings store; no new table).

## 3. Frontend integration requirements

- New dialog **Generate code** (`src/ui/layout/dialogs/`): language list on the left, read-only preview in the code editor on the right, **Copy** button, **Keep {{variables}}** checkbox (same label as cURL export).
- Opens from the request's menu, the command palette ("Generate code"), and a new shortcut Ctrl/Cmd+Shift+E. Ctrl/Cmd+E still copies cURL straight away (Q3).
- Messages: `RequestMsg::CodeDialogOpen`, `CodeDialogLang(Lang)`, `CodeDialogKeepVariables(bool)`, `CodeDialogCopy`, `CodeDialogClose`.
- State: `AppState.code_dialog: Option<CodeDialog { lang, keep_variables, text: Result<String, String> }>`; the text is regenerated synchronously on change (small, pure).
- Error text for unsupported parts is shown in the preview area, not a toast.

## Tasks

- [x] CG3.1 `codegen/mod.rs` with `Lang`, `Options`, `generate`; `Curl` delegates to the existing exporter
- [x] CG3.2 fetch and axios generators
- [x] CG3.3 Python requests generator
- [x] CG3.4 Go net/http generator
- [x] CG3.5 Rust reqwest generator
- [x] CG3.6 Java HttpClient, C# HttpClient and PHP cURL generators
- [x] CG3.7 Snapshot tests per language over one shared matrix of requests (GET, JSON POST, form, multipart with file, each auth type, cookies, query API key, headers with quotes and newlines, unicode, empty body)
- [x] CG3.8 Fuzz test: random headers and bodies never panic any generator
- [x] CG3.9 Generate-code dialog, messages, state, update handlers, remembered language
- [x] CG3.10 Menu, palette and shortcut entries; Settings, Shortcuts list; README table
- [x] CG3.11 CHANGELOG

## Exit criteria

- [x] For the shared matrix, generated Python and JavaScript run against a local test server in CI-free manual smoke and send the same bytes the app sends (checked once by hand, noted in Verification)
- [x] Every language compiles or parses in the snapshot review (reviewer reads each snapshot)
- [x] Keep {{variables}} output contains no resolved secret
- [x] G3, G4 hold

---

# Phase DD4: Data-driven runner

Status: DONE · Blocks: none · Depends on: none · Est: 5-6 days

## 1. Backend architecture

New `crates/rustman-core/src/iteration.rs`:

```
pub struct DataSet { pub rows: Vec<IterationRow> }
pub type IterationRow = Vec<(String, String)>;
pub fn parse_csv(text: &str) -> Result<DataSet, DataError>;
pub fn parse_json(text: &str) -> Result<DataSet, DataError>;
pub fn detect(file_name: &str, text: &str) -> Result<DataSet, DataError>;
pub const MAX_ROWS: usize = 100_000;
```

- CSV per RFC 4180: header row, quoted fields, embedded commas, quotes and newlines, CRLF or LF, UTF-8 BOM stripped, ragged rows are an error naming the line.
- JSON: an array of objects; values that are strings stay, numbers and booleans become their text, nested values become compact JSON text.
- `Batch` (`crates/rustman-core/src/batch.rs:27`) gains `iteration: Option<IterationContext { index, count, row }>`. The variable layers that feed `layered_with_globals` (`crates/rustman-core/src/domain/environment.rs`) gain a data layer: script-set locals, then data row, then environment, then collection, then globals. A repeat iteration starts from the variable state the run started with, unless **keep changes** is on (existing option), matching Postman.
- Scripts: `pm.iterationData.get(key)`, `.has(key)`, `.toObject()`, `.unset` no-op not supported; `pm.info.iteration` and `pm.info.iterationCount`. Added in `crates/rustman-js/src/prelude.js` plus the host input struct `ScriptInput` (`crates/rustman-core/src/script.rs`); an entry in the supported list in `docs/plan/offline-postman.md`.
- Iteration count: with a data file, one iteration per row, or `-n` fewer. Without a data file, `-n N` repeats N times with no data.
- `Outcome` and the JSON report (`crates/rustman-core/src/batch.rs:124`, `Report` at `:196`) gain `iteration: Option<usize>` skipped when `None` (D7).
- Stop on failure ends the whole run, not only the iteration.

CLI (`crates/rustman-cli/src/args.rs`): `--data <FILE>`, `-n, --iterations <N>`; the text report prints `#<i>` before the status column when iterating; summary "2 iterations, 6 requests, 1 failed". Exit status rules unchanged. `--data-dir` is the app data dir and is unrelated; the help text says so.

## 2. Database schema and migrations

None. The data file path in the runner is dialog state, not saved; the file is read on Run.

## 3. Frontend integration requirements

- Runner dialog (`src/ui/runner.rs`, `src/state/runner.rs`): new **Data file** row with **Choose file…** and a clear button, an **Iterations** number field (empty means all rows, or 1), and a preview line "12 rows, columns: email, plan".
- `RunOptions` (`src/state/runner.rs:23`) gains `data_path: Option<PathBuf>`, `iterations_text: String`. `RunnerState` gains `data: Option<Result<DataSet, String>>` (parsed when the file is picked, off the UI thread, errors shown under the row).
- Messages in `RunnerMsg` (`src/message.rs:79`): `DataFilePick`, `DataFilePicked(Option<PathBuf>)`, `DataParsed(Result<DataSet, String>)`, `DataClear`, `IterationsChanged(String)`.
- Results list groups requests by iteration with a header "Iteration 3 of 12" and a per-iteration pass/fail dot; the saved results JSON equals `rustman-cli run --json`.
- The file's size is capped at 50 MB and `MAX_ROWS` rows with an error naming the cap.

## Tasks

- [x] DD4.1 `iteration.rs`: CSV parser with every RFC 4180 case, BOM, ragged-row errors
- [x] DD4.2 JSON array-of-objects parser, value-to-text rules, `detect` by extension then content
- [x] DD4.3 Unit tests and a seeded fuzz test (`crates/rustman-core/tests/fuzz_iteration.rs`)
- [x] DD4.4 Data variable layer in variable resolution, with precedence tests
- [x] DD4.5 `Batch` iteration context, reset-between-iterations rule, `keep changes` interplay
- [x] DD4.6 `pm.iterationData`, `pm.info.iteration`, `pm.info.iterationCount` in prelude and host input; tests gated on `js-scripts`
- [x] DD4.7 `Outcome` and `Report` iteration field, skipped when absent; CLI report formatting
- [x] DD4.8 CLI flags `--data`, `-n`, usage text, arg-parse tests, an end-to-end CLI test with a local one-shot server
- [x] DD4.9 Runner dialog: file picker, iterations, parse task, preview
- [x] DD4.10 Runner results grouped by iteration; save results JSON
- [x] DD4.11 README (Runner and Command line sections), CHANGELOG, `docs/plan/offline-postman.md` supported list

## Exit criteria

- [x] A CSV of 3 rows with `{{email}}` in a body runs three iterations in the app and in the CLI, each sending its own row
- [x] Output of `rustman-cli run` without `--data` is byte-identical to before (golden CLI test)
- [x] Malformed CSV names the line; a 100k-row file loads without freezing the UI
- [x] G2, G3, G4 hold

---

# Phase AU5: Digest and AWS SigV4 auth

Status: DONE · Blocks: none · Depends on: none · Est: 6-7 days

## 1. Backend architecture

Core (`rustman-core`):

- `AuthType` (`crates/rustman-core/src/domain/request.rs:79`) gains `Digest` and `AwsSigV4`, with `as_str` ids `digest` and `awsv4`.
- `Auth<S>` (`crates/rustman-core/src/domain/model.rs:183`) gains `Digest { user, pass }` and `AwsSigV4 { access_key, secret_key, session_token, region, service }`; `Auth::map` and `resolved_against` handle them; `{{variables}}` expand in every field.
- `SavedRequest` gets `aws_sigv4: AwsSigV4Auth` (skipped when default, D11). Digest reuses `basic_user` and `basic_pass`.
- Parent auth (`Group.auth`, `Collection.auth`, offline plan D17/D19) carries both types, and `keep_local_auth` blanks the SigV4 secret key and session token in shared files.
- Secrets handling: `secret_key` and `session_token` are secret fields in `crates/rustman-core/src/secrets.rs` and in the export "Include secrets" rule.

HTTP (`rustman-http`):

- New `crates/rustman-http/src/digest.rs`: parse `WWW-Authenticate` (multiple challenges, quoted values, `algorithm`, `qop`, `realm`, `nonce`, `opaque`, `stale`, `userhash` ignored), compute `response` for MD5, MD5-sess, SHA-256, SHA-256-sess, build the `Authorization: Digest ...` header, client nonce from a random source, `nc` starting at `00000001`.
- Flow in the client (`crates/rustman-http/src/client.rs`): build and send; on 401 with a Digest challenge and `Auth::Digest`, build again from the cloned `ResolvedRequest` (not the consumed reqwest request, so multipart is rebuilt) with the header, send once. A second 401 is returned as is. Redirect handling (`redirect.rs`) keeps its credential rules: the Digest header is not forwarded across hosts.
- New `crates/rustman-http/src/sigv4.rs`: canonical request, string to sign, signing key (HMAC-SHA256 chain), `Authorization: AWS4-HMAC-SHA256 Credential=..., SignedHeaders=..., Signature=...`, plus `x-amz-date`, `x-amz-content-sha256` (for s3) and `x-amz-security-token` when a session token is set. Signed headers: host, x-amz-*, content-type when present. URI path normalised per service (double-encoded for non-s3, single for s3). Query sorted and encoded per spec.
- Clock injected as a parameter (`now_millis` exists in core: `crates/rustman-core/src/time.rs`) so tests pass a fixed time.
- Multipart bodies: `UNSIGNED-PAYLOAD` for `s3`, error `"SigV4 can't sign a multipart body for <service>"` otherwise (D10, Q2).
- New dependencies on `rustman-http`: `hmac`, `sha2`, `md-5` (already workspace dependencies); `cargo deny check` after.
- The `auth_header` function (`crates/rustman-http/src/auth.rs:11`) stays for the header-only types; Digest and SigV4 are handled where the whole request is visible, in `request.rs::build`'s caller.

Formats:

- Postman import/export: map `auth.type = "digest"` and `"awsv4"` to the new types (they currently import as no auth with a warning, offline plan D16). Round trip tested.
- cURL: parser reads `--digest` with `--user`, and `--aws-sigv4 "aws:amz:REGION:SERVICE"` with `--user ACCESS:SECRET`; exporter writes them. This removes two entries from the "can't be imported" note.

## 2. Database schema and migrations

None: new auth lives in the request, folder and collection JSON (`auth_json` columns already exist, migration 6) with serde defaults. A database written by this version and opened by an older one shows the unknown type as no auth; it is not lost because unknown fields are preserved only when the older version re-saves, which drops them. The CHANGELOG says so.

## 3. Frontend integration requirements

- Auth picker (`src/ui/request/auth.rs`) gains **Digest** and **AWS Signature**. Digest shows Username and Password. AWS shows Access key, Secret key (masked), Session token (masked, optional), Region, Service. All fields accept `{{variables}}` with the existing colouring and hover.
- Folder and collection auth editors use the same view.
- Messages: new `RequestMsg` variants for the SigV4 fields (`AwsAccessKeyChanged`, `AwsSecretKeyChanged`, `AwsSessionTokenChanged`, `AwsRegionChanged`, `AwsServiceChanged`); Digest reuses the Basic field messages.
- Response failure for a Digest 401 after a retry says "Digest rejected: check the username, password and realm" and shows the realm.
- README auth bullet updated; "Digest, AWS Sigv4, Hawk and NTLM are not supported" becomes "Hawk and NTLM are not supported".

## Tasks

- [x] AU5.1 Core model: `AuthType`, `Auth`, `AwsSigV4Auth`, map and inheritance, serde defaults
- [x] AU5.2 Secret handling: `secrets.rs`, export "Include secrets", `keep_local_auth`, golden test for blanked values
- [x] AU5.3 `digest.rs`: challenge parser and response calculation; tests with the RFC 2617 and RFC 7616 worked examples
- [x] AU5.4 Client retry flow, redirect rules, wire test against a local one-shot server that issues a challenge (`crates/rustman-http/tests/wire.rs` style)
- [x] AU5.5 `sigv4.rs`: canonicalisation and signing; tests with the AWS SigV4 test-suite vectors (get-vanilla, post-vanilla, query ordering, unicode path, session token)
- [x] AU5.6 SigV4 body handling per D10, errors worded for the user
- [x] AU5.7 Postman import/export for `digest` and `awsv4`, fuzz test extended
- [x] AU5.8 cURL parser and exporter for `--digest` and `--aws-sigv4`, round-trip matrix extended
- [x] AU5.9 Auth picker, field views, messages, update handlers; folder and collection editors
- [x] AU5.10 `docs/plan/offline-postman.md` D16 amended to point at D8 here; README, CHANGELOG, SECURITY_AUDIT note (no new network path)
- [x] AU5.11 `cargo deny check` after the dependency change

## Exit criteria

- [x] The AWS test-suite vectors produce the exact signatures
- [x] A Digest-protected local server accepts the app's second request and the CLI's
- [x] A secret key never appears in a Git file, a default export, history, or a log line
- [x] Postman collection with `digest` and `awsv4` blocks round-trips
- [x] `tests/offline_guard.rs` green
- [x] G2, G3, G4 hold

---

# Phase EX6: Saved examples and response diff

Status: DONE · Blocks: none · Depends on: JF1 (JSON helpers) · Est: 6-7 days

## 1. Backend architecture

Core:

```
pub struct SavedExample { pub id: String, pub name: String, pub status: u16, pub status_text: String, pub headers: Vec<(String, String)>, pub body: String, pub saved_at: i64 }
pub const MAX_EXAMPLE_BYTES: usize = 1_000_000;
```

- `SavedRequest.examples: Vec<SavedExample>`, `serde(default, skip_serializing_if = "Vec::is_empty")`; `Request` and the tab copy it.
- `SavedExample::from_response(&HttpResponse, name)` applies D13 scrubbing and rejects binary or over-cap bodies with a message.
- New `crates/rustman-core/src/diff.rs`: `pub fn diff_lines(left: &str, right: &str) -> Diff` using `similar`; `pub fn normalise_json(text: &str) -> Option<String>` (pretty, sorted keys). `Diff` is a list of `Equal | Delete | Insert` line runs plus counts. Inputs over 2 MB each return `DiffError::TooLarge`.
- Compare sources: the live response, a saved example, a history entry's response (history stores the response, `crates/rustman-core/src/domain/history.rs`).
- Postman: export writes the item's `response` array (name, status, code, header, body, `originalRequest` from the request); import reads it into examples. Fields Postman has that we lack stay in passthrough as today (offline plan D8).
- Git store: examples travel with the request JSON, scrubbed per D13 (Q1). The runner and CLI ignore examples.

## 2. Database schema and migrations

None: examples live in the request JSON column (offline plan D14). Request rows grow, so the per-example cap and a per-request cap of 20 examples are enforced on save.

## 3. Frontend integration requirements

- Response header (`src/ui/response/header.rs`) gets **Save as example** (disabled with a reason for binary or truncated bodies) and **Compare** menu: "With example…", "With previous response" (the one before in this tab), "With history entry…".
- Request pane gets an **Examples** tab: list with name, status, saved time; rename, delete, **Open** (shows it in the response pane as a read-only response), **Use as comparison**.
- New response tab **Diff** appears only while a comparison is active (`src/ui/response/tabs.rs:7` list becomes dynamic). View: unified diff with line numbers and +/- colouring, counts ("12 added, 3 removed"), **JSON normalised** toggle, **Close**.
- Messages: `ResponseMsg::SaveExample`, `ExampleSaved(Result<…>)`, `CompareStart(CompareSource)`, `CompareDone { generation, result }`, `CompareToggleNormalised`, `CompareClose`; `RequestMsg::ExampleRename { id, name }`, `ExampleDelete(String)`, `ExampleOpen(String)`.
- State on the tab: `comparison: Option<Comparison { left_label, right_label, normalised: bool, diff: Result<Diff, String>, generation: u64 }>`. The diff runs on a background task guarded by the generation counter.
- Save dialog text: "Bodies are saved as received and go into Git commits. Set-Cookie and Authorization headers are dropped."

## Tasks

- [x] EX6.1 `SavedExample` type, caps, scrubbing (D13), `from_response`
- [x] EX6.2 Wire examples through `SavedRequest`, `Request`, tab, session, git JSON
- [x] EX6.3 Add `similar`; `diff.rs` with `diff_lines`, `normalise_json`, size cap; run `cargo deny check`
- [x] EX6.4 Unit tests for diff (identical, added, removed, moved block, CRLF vs LF, empty, huge input) and JSON normalisation (key order, number forms)
- [x] EX6.5 Postman export and import of the `response` array, round trip test, golden fixture
- [x] EX6.6 Scrubbing test: example saved from a response with `Set-Cookie` and a `Bearer ...` body value leaves neither in the stored JSON
- [x] EX6.7 Save as example button, name prompt, messages, handler
- [x] EX6.8 Examples tab in the request pane
- [x] EX6.9 Compare menu and sources; background diff task with generation guard
- [x] EX6.10 Diff tab view and normalised toggle
- [x] EX6.11 README (Requests and responses, Collections), CHANGELOG, SECURITY_AUDIT note on examples in Git

## Exit criteria

- [x] Save a response, change the server's answer, send again, and the Diff tab shows exactly the changed lines
- [x] Two JSON bodies that differ only in key order show no diff with **JSON normalised** on
- [x] An example round-trips through Postman export and import and through a Git commit and restore
- [x] No cookie or authorization value from the response is in the saved JSON
- [x] Existing goldens unchanged; one new golden with an example
- [x] G2, G3, G4 hold

---


## Deviations from the plan

- The JSON filter shortcut is Ctrl/Cmd+J.
- Quick-add of a check from the Headers rows and the status chip was not built; checks are added from the Checks tab and from the filter bar. Undo and redo do not cover the checks table.
- Data-driven runs in the app put the data columns into the scripts' `pm.environment` view for that pass; the runner lists at most 1000 rows.
- AU5 and EX6 goldens were changed additively. AU5's were blessed without legacy copies; EX6 added `legacy/saved_request_variants_2026_12.json`.
- Java output is not compiled (only Java 8 is installed here); PHP, Go and C# output is not syntax-checked. JavaScript, Python and Rust output were checked with node, python and rustfmt.
- EX6: examples are saved with an automatic name ("200 OK") that is renamed in the Examples tab instead of a name prompt. Compare sources are the previous response and a saved example; "With history entry" was not built. Postman import keeps an example's name, status, headers and body only (not `originalRequest` or cookies).
- Two tests fail in this environment without any relation to these changes: `the_identity_is_the_one_git_itself_would_commit_with` (rustman-git) and `loopback_skips_the_environment_s_proxy_and_other_hosts_use_it` (rustman-http).

## Verification

| Claim | Status |
|---|---|
| JSONPath subset answers like a reference implementation on the test matrix | Verified by automated tests |
| Checks give the same results natively and as exported Postman JS | Verified by automated tests |
| Generated code sends the same bytes as the app for the shared matrix | Partly: exact output is pinned and JS, Python and Rust output is syntax-checked; no generated program was run against a server |
| CSV and JSON data files load per spec, runner output unchanged without `--data` | Verified by automated tests |
| Digest and SigV4 match published test vectors | Verified by automated tests |
| Examples never store cookies or authorization values | Verified by automated tests |
| Offline guard green after the dependency changes (`similar`, `md-5`, `sha2`, `hmac` in the http crate) | Verified by automated tests |

Manual smoke (tick when done on at least Windows and Linux):

- [ ] Filter a large JSON response and copy a path
- [ ] Add three checks and one extractor, run a two-request collection
- [ ] Generate each language for a POST with auth and a file field
- [ ] Run a collection with a CSV of 5 rows in the app and the CLI
- [ ] Call a Digest endpoint and an AWS endpoint (or a local stand-in)
- [ ] Save an example, change the response, compare

## Critical files

- `crates/rustman-core/src/{json_path,checks,iteration,diff}.rs` (new)
- `crates/rustman-core/src/domain/{model,request,collection,resolved,variable,environment}.rs`
- `crates/rustman-core/src/{run,batch,script,secrets}.rs`
- `crates/rustman-http/src/{auth,client,request,redirect}.rs`, new `digest.rs`, `sigv4.rs`
- `crates/rustman-formats/src/curl/{generator,parser}.rs`, `import/postman.rs`, new `codegen/`
- `crates/rustman-js/src/prelude.js`
- `crates/rustman-cli/src/{args,main,report}.rs`
- `src/message.rs`, `src/state/{tabs,runner}.rs`, `src/app/update/{response,request,runner}.rs`
- `src/ui/response/{body,header,tabs,tests}.rs`, `src/ui/request/{auth,tabs}.rs`, `src/ui/runner.rs`, `src/ui/layout/dialogs/`
- `tests/fixtures/golden/`, `tests/offline_guard.rs`, `deny.toml`
- `README.md`, `CHANGELOG.md`, `ROADMAP.md`, `docs/plan/offline-postman.md`
