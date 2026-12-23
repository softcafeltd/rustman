# Rustman development notes

This is the maintainers' guide to how Rustman is built, what is solid, and what is still rough. Read it before a non-trivial change, together with [CONTRIBUTING.md](../CONTRIBUTING.md). Rustman is an [iced](https://iced.rs) API client in a Cargo workspace: the app in `src/` (about 40k lines) and library crates in `crates/` (about 29k), tests included. Scripts are JavaScript, run by the `rustman-js` crate on boa. The app's entry point is `src/main.rs`, which calls `app::run` in `src/app/mod.rs`.

Where something is stubbed or half wired, this guide says so. If you find it out of date, please fix it in the same pull request as the code.

## Toolchain

You need Rust 1.91 or newer: the script engine (`boa_engine`) needs it. The manifests declare it as `rust-version`, so clippy never suggests anything newer. The latest stable Rust works. The editor fork is vendored in `vendor/iced-code-editor`, so there are no git dependencies. You also need a C compiler and CMake, because git2 builds vendored libgit2 and OpenSSL and rusqlite bundles SQLite, all from source. On Linux add the X, xkb and dbus dev packages: `libxkbcommon-dev libxkbcommon-x11-dev libxi-dev libx11-dev libxcb1-dev libxcb-xkb-dev libdbus-1-dev pkg-config cmake build-essential`.

- `cargo build --release` builds the app at `target/release/rustman`. A plain `cargo build` in the root builds only the app package.
- `cargo build --release -p rustman-cli` builds the command line runner at `target/release/rustman-cli`.
- `cargo run` for day to day work.

This fork has no self-update and never opens a browser, so there is nothing to compile out for packaging. `--no-default-features` builds without the JavaScript engine (the `js-scripts` feature): scripts still import and export, but a script with code fails with a message saying the build has no engine. It also builds without `rumqttc` (the `mqtt` feature): MQTT requests can be edited, but connecting fails with a message. The same goes for gRPC and the `grpc` feature (`tonic`, `prost-reflect`, `protox`). `cargo deny check` covers advisories, licenses and sources, and `tests/offline_guard.rs` fails if a hard-coded outside host, a git dependency or an updater or telemetry crate appears.

## Workspace layout

The root package is the `rustman` app (iced). Everything below the UI lives in library crates under `crates/`, and none of them depends on iced. Dependencies point one way. `rustman-core` depends on no other Rustman crate, the other libraries depend on core alone, and only the app and `rustman-cli` combine several. Each crate in the table depends only on crates above it.

| Crate | What it owns | Depends on |
|-------|--------------|------------|
| `rustman-core` | The domain model, pure helpers and ports, no I/O. `domain::{collection, group, request, model, resolved, headers, ids, response, environment, history}`: `model::Request` keeps every auth scheme's and body kind's settings, and `effective()` is what is sent; `resolved::ResolvedRequest` is a request with its variables expanded, the one input to transports and exporters. `run` (`Runner`, the `HttpTransport` and `Clock` ports, `Response`, `SendOptions`), `script` (the `ScriptHost` port, `DisabledHost`, `ScriptChain`; `prepare` runs the pre-request scripts and `run_tests` the test scripts), `script_chain` (builds the chain from the global script, the collection and its folders), `dynamic` (`{{$guid}}` and the other generated variables), `domain::oauth2` and `domain::variable`, `store` (`Workspace`, `Change`, and the `WorkspaceStore`/`HistoryStore`/`SessionStore` ports), `secrets` (which saved values are credentials, and `strip_secrets`), `template` (`substitute`, `resolve_url`), `text`, `url`, `time`, `jwt`. | serde, serde_json, uuid, base64, hmac, sha2 |
| `rustman-formats` | Import and export. `curl` (shell → options → parser, and `export` from a `ResolvedRequest`), `import` (`FormatRegistry` ranking HTTPie, Postman, OpenAPI/Swagger and the native format by how sure each is; `import_collection` returns the collections with their warnings; `classify_pasted_command`; `ExportOptions` with `include_secrets`), `har` (HAR files to requests, and `Capture`s to HAR), and `html` (readable text from HTML responses). Fixtures live in `crates/rustman-formats/tests/fixtures/`. | core, serde_json, serde_yaml |
| `rustman-http` | The transport. `ReqwestTransport` implements `HttpTransport`; it decodes gzip, deflate, br and zstd itself, so the size cap applies to the decoded body and the response keeps its wire headers and wire size. `TlsOptions` with `TlsPin`, `build_client_with`, `make_jwt`, and `websocket` (tokio-tungstenite). | core, reqwest, async-compression, tokio |
| `rustman-js` | `JsHost`, the one `ScriptHost`, over `boa_engine`. Each run gets a worker thread and a fresh context, a loop and recursion limit and a 15 second deadline, and no file or network access. `prelude.js` defines `pm`, `expect`, `console`, the legacy `postman.*` globals, `btoa`/`atob`, `CryptoJS` and `require` for `crypto-js` and `uuid`; `native.rs` supplies the hashes, HMACs and UUIDs. The app and the CLI share it behind the `js-scripts` feature. | core, boa_engine, sha1, sha2, md-5, hmac, uuid |
| `rustman-serve` | Servers on this computer, bound to `127.0.0.1` in code. `Listener` accepts connections (hyper, HTTP/1 and HTTP/2, 1 000 at once, a two-second drain on stop) and hands requests to a handler; `MockServer` answers them with a `rustman_core::mock::MockEngine` that can be replaced while it runs, and reports `ServeEvent`s; `ProxyServer` is a forward proxy that streams requests through a `reqwest` client and `CONNECT` tunnels unread, or decrypted for chosen hosts with certificates its `CertificateAuthority` signs, and reports each as a `rustman_core::capture::Capture`. | core, hyper, hyper-util, rcgen, reqwest, rustls, tokio |
| `rustman-store` | SQLite persistence (rusqlite). `SqliteStore` implements the core storage ports, and `StoreThread` runs one on its own thread, jobs in order. Also free functions over a `Connection`, the interface the app still uses: collections, groups, requests, environments, history (with `history_summaries` that never read requests, and bodies over 10 MiB left out), and the session blob, generic over its type. Numbered migrations tracked in `PRAGMA user_version`; multi-statement writes run in a savepoint. `data_dir` holds the lock that lets one process write a data directory. | core, rusqlite, tokio (sync) |
| `rustman-git` | `vcs` (the git working tree with one JSON file per collection, via git2 and your system git: history, branches, remotes, identity, and keeping local secrets on read-back) and `repos` (the `git_repos.json` registry). Writes are atomic. | core, git2 |
| `rustman-cli` | The `rustman-cli` binary. `rustman-cli run <SOURCE>` sends a collection's requests from a Rustman or Postman file, or from the app's saved data, with `--env`/`--var`, a table or `--json`, and exit status 1 when a request fails: no response, a status from 400, or a failed test. It runs the pre-request and test scripts (plus the app's global ones for a saved collection) unless `--no-scripts`, and what one request's scripts set, the next one reads. `rustman-cli flow <SOURCE> --flow <NAME>` runs a flow through `rustman_core::flow::run` with the same options, output and reports. | core, formats, http, js, store |
| `rustman-testkit` | Dev-only: deterministic fixture builders, JSON comparison, and self-cleaning temp dirs, shared by every crate's tests and by the app's golden tests. | core |

The app depends on core, formats, git, http, js and store.

Each library crate uses a typed `thiserror` error. At the boundary the ports report `TransportError`, `ScriptError` and `StoreError`, and the older free functions `Result<_, String>`; all carry text worded for the user.

## App architecture

Inside the app, `src/` splits into six concerns.

| Module | What lives there |
|--------|------------------|
| `domain/` | Re-exports `rustman_core::domain`, so `crate::domain::…` paths keep working. |
| `state/` | Mutable runtime state. `RequestTabState` and `TabSnapshot` (`tabs.rs`), `AppSession` (`session.rs`), sidebar and Git panel state. This is the in-memory model the UI draws and the reducers change. |
| `services/` | `curl`, `import`, `websocket`, `vcs` and `repos` re-export the crates above, and `http` re-exports `rustman-http` plus the app's `HttpResult`. `storage` re-exports `rustman-store` and fixes the session type to `AppSession`. The app's own: `format.rs` (response search and paging, plus re-exports of `rustman_core::text::pretty_json` and `rustman_formats::html`), `files.rs` (reading picked files without trusting their reported size, so `/dev/zero` and FIFOs are refused), and `spreadsheet.rs`. |
| `app/` | The core. `mod.rs` holds `AppState` and the `update()` entry, `boot.rs` builds the first state from SQLite, `session.rs` persists the session (debounced, written on the store thread), `store.rs` queues writes on the storage thread, `request_ops.rs` sends the active tab, `scripting.rs` saves what scripts change, `subscription.rs` wires events, and `update/` holds the per-message reducers. |
| `ui/` | View code only. It reads `AppState` and emits messages. It never mutates state. |
| `jobs/` | Background task bookkeeping. `JobManager` (`manager.rs`) is a per-tab generation and cancellation slot table keyed by `JobKind`. |

### The update loop

It is a normal iced Elm app. One `AppState`, one `Message` enum (`src/message.rs`), one `update(&mut AppState, Message) -> Task<Message>` reducer, and one `view(&AppState) -> Element<Message>`. The reducer fans out by message family into the handlers under `src/app/update/`.

Side effects never run inline in the reducer. They go out as `Task::perform(future, map_to_message)` and come back into `update()` as a new message when they finish. Sending a request, running its scripts, connecting a WebSocket and Git work are all tasks; SQLite writes go to the store thread (see Persistence).

`src/app/subscription.rs` wires the rest: the global key listener (only window close while a dialog is open, so keys can't act behind it), Tab focus cycling, modifier tracking, a WebSocket stream per connected tab, the autosave tick while the session has unsaved changes, the store thread's failure feed, `window::frames()` only while something app-level animates (the launch splash or a loading request), the system theme feed only while Appearance is Automatic, and the tree drag gesture events only while a drag is in progress. The key guard widget (`ui/widgets/key_guard.rs`) takes Ctrl/Cmd+Enter, L, K, S, `/`, Tab and PageUp/PageDown before a text field or code editor sees them, so Ctrl/Cmd+Enter sends instead of inserting a newline in the body. The variable hover widget (`ui/widgets/var_hover.rs`) wraps the URL editor and the value inputs: it shapes the field's text into one span per `{{name}}`, hit-tests the pointer against it, publishes `VarCardMsg::Opened` after a short rest, and floats the edit card (`ui/request/var_card.rs`) as its own overlay; the card closes on Esc, a click outside, or shortly after the pointer leaves both. iced keeps a `text_input`'s scroll offset private, so an input whose text is wider than the box gets no hover card or colour. The same widget paints a tint and underline under each `{{name}}` of a `text_input` (defined or not, from `Vars::colors`), and hit-tests a masked field on its dots. The body editors use the widget's `Locator` instead of a shaped paragraph: the vendored `iced-code-editor` has `set_decorator` (tint and underline per line, repainted when the revision changes), `position_under` and `span_rect` (pointer to character and span to rectangle, in widget coordinates), and the app turns those into the hover target in `Vars::wrap_editor`.

Background jobs are superseded, not raced. `JobManager::start` cancels the slot's previous token, bumps the generation, and hands back a new token. When a result lands, the handler drops it unless the generation still matches. That is how a second Send on the same tab cancels the first, and how a late result of a cancelled request, parse or format is thrown away.

### Sending a request

`request_ops::send_request` does what `Runner::run` does, split where the app has to touch its state:

1. `tab.to_request()` builds a `Request`, with the auth it inherits filled in from its folders and collection (`with_inherited_auth`). `send_request` marks the tab loading and runs `prepare` on a blocking task: the global script, the collection's, each folder's from the outermost in, then the request's own, each on its own worker. The task works on copies of the active environment and the request, and returns `AppMsg::PreRequestDone`.
2. `finish_pre_request` copies the changed environment variables back by id, applies collection variable changes (they become current values and stay local) and, unless a script failed or the send was replaced, resolves `{{variables}}` after the scripts, so a value `set_env` wrote is the one sent, and `Runner::execute` sends it as a task. A failed script shows its error as the response. With a protected environment active (`AppEnvironment::protected`), the send stops twice to ask: in `ask_or_send` before anything runs, and here when a script changed the method to one that can change data. `state::protection::Protection` holds the open question, the tabs confirmed for their current send and the ten-minute snoozes, all in memory only. Last, `rustman_core::leaks::find_leaks` looks at the resolved request; what it finds goes to the tab's `leak_warning` and nothing is sent until `RequestMsg::LeakAccepted` starts the send again with those leaks accepted.
3. When `AppMsg::HttpResponse` arrives with a current generation, the request goes into history as sent, under a new id, and the test scripts run on a blocking task against the request as sent, returning `AppMsg::TestsDone`. A response with no test scripts starts no task. Environment and collection changes from the scripts are applied even if a newer send has replaced this one; the Tests view only shows the current send's results.

`rustman-cli` calls `Runner::run`, which does all three in one call.

### Persistence

There are two storage layers and they are not equals.

1. **SQLite (`rustman-store`) is the source of truth.** Collections, requests, environments, history, and the session blob are read at boot and written on every change. A `SavedRequest` is serialized whole to JSON and kept as a row. The data directory is `dirs::data_dir()/rustman` (`~/.local/share/rustman` on Linux), and the CLI reads the same one unless given `--data-dir`.

   Boot reads everything in one snapshot before the first frame, then hands the connection to a `StoreThread` (`app::store`). From then on every write is queued there as one transaction, in order, so the UI thread never waits on SQLite; a failure comes back as `AppMsg::StoreFailed` and shows in the status line. The session is snapshotted on the UI thread but serialized and written on the store thread, 1.5 s after the last change (`session::AUTOSAVE_PAUSE`), and switching tabs writes nothing. `session::save_before_exit` writes the session only if something changed and waits for it before the process ends. Only one process writes a data directory: a second one, or a build older than the database's schema, opens it read-only and says so.

   Credential fields are sealed at rest by `rustman_store::vault`. Boot calls `vault::unlock` right after opening the data: it reads the key from the OS keyring (`OsKeyring`, one entry per data directory), seals a never-sealed database once (backup `rustman.db.pre-vault`, one savepoint, then `VACUUM`), and binds the vault to the database file for the whole process. From then on every store module seals what it writes and unseals what it reads through `Sealer`, whichever connection is used; the fields are the ones `rustman_core::secrets` lists, so stripping for git and exports and sealing cover the same set. The session's open tabs are sealed by `services::storage::save_sealed_session` and opened by `load_session`. A wrong or missing key makes the app read-only, no keyring leaves secrets plaintext with a warning, and tests boot with `MemoryKeyStore` (`boot::load` uses one that is unavailable, so test databases stay plaintext unless a test passes its own to `boot::load_with`).

2. **The git store (`rustman-git`) sits on top of SQLite as a version layer.** It is a git repo with one pretty-printed `{collection_id}.json` per collection (the `Collection`, its requests and its folders) and a `global.json` with the global scripts. Commits are manual; there is no commit on save. The store is two way: restore reads a commit's collections back into SQLite and the live state, and clone, open folder, pull and branch switch read the working tree back through `load_collections_from`. Clone, fetch, pull and push run through your system git, so they reuse your SSH keys and logins. Branches, the working diff, the log and multiple repos are wired in the Source Control panel.

   - Files are written atomically with secrets blanked by `rustman_core::secrets::strip_collection_secrets`: bearer tokens, Basic passwords, API key values, JWT secrets, cookie values and credential header rows. A value that is only `{{variable}}` placeholders is kept. Query params are not touched.
   - Reading back runs `vcs::keep_local_secrets`, so a blank from git never replaces a value kept locally.
   - Collection ids are validated before they become file names. A file Rustman can't read as its own collection is never overwritten, deleted or treated as a removed collection.
   - Git jobs run one at a time (`app/update/git/jobs.rs`) and a stale result is dropped. System git runs with `GIT_TERMINAL_PROMPT=0` and is killed after 10 minutes, and credentials are removed from its error messages.
   - `vcs::checkout_branch` in `Checkout::Safe` mode refuses while anything is uncommitted; the panel then offers commit or discard. After a pull, branch switch or restore, clean tabs reload in place and edited tabs offer Reload or Keep mine.

### Git identity

`state::git::commit_identity` picks the author. If both name and email are set in Settings → Git, they are used. Otherwise it is `user.name` and `user.email` as `git config` resolves them in that repo, conditional includes and the global config included (`vcs::resolve_identity`). With neither, the commit is blocked with a message saying where to set it. There is no hardcoded fallback, and Rustman never writes git config.

## Testing

Run `cargo test --workspace --all-targets`, and again with `--no-default-features`; CI runs both.

### Golden format tests

`src/golden_tests.rs` pins every format Rustman writes to disk or exports: the DB rows and schema, the session, native collection exports, the git working tree, the Postman export and the git repo registry. The fixtures are in `tests/fixtures/golden/`. Each one has two tests: it reads back through the real entry point and re-saves without loss, and today's serializer, fed the builders in `test_support`, produces exactly that file. `legacy/` holds hand-written copies of files older builds wrote, so files users already have keep loading. They are only read.

A golden test that fails means a saved file changed shape. Fix the code, unless the format change is intended. Only then:

1. Copy each golden it changes to `legacy/<name>_<yyyy_mm>.json`.
2. Run `RUSTMAN_BLESS=1 cargo test` to rewrite the goldens. It is refused when `CI` is set.
3. Run `cargo test` again without it, and review the diff under `tests/fixtures/golden/` before committing it.

Never bless to make a refactor pass.

### Fuzz and property tests

`crates/rustman-formats/tests/fuzz_curl.rs`, `fuzz_import.rs` and `fuzz_html.rs`, and `crates/rustman-core/tests/fuzz_template.rs`, drive the parsers with a seeded generator, so every run is deterministic. They check three properties: no input panics (release builds abort on panic), large inputs parse in linear time, and a request exported as cURL imports back as the same request. `RUSTMAN_FUZZ_CASES` scales the case counts up for long runs; the defaults keep each test under two seconds in a debug build.

### Wire tests

`crates/rustman-http/tests/wire.rs` sends requests through the real transport to a one-shot server on a free local port and checks the raw bytes it received: headers, query strings, bodies, multipart, redirects and response decoding. `websocket.rs` does the same for WebSocket. In the app, `request_ops` has a test that sends with scripts to a local server and checks that `set_env` and `set_body` reach the wire.

The other integration suites are `rustman-store/tests/` (storage, workspace, data directory, vault), `rustman-git/tests/vcs.rs`, and `rustman-cli/tests/cli.rs`.

### CI and lints

`.github/workflows/ci-iced.yml` builds the release app on Linux x86_64 and aarch64, checks the `--no-default-features` build, runs the tests in both feature sets, and lints. The lint policy:

- Every crate in `crates/` must pass `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`, with the curated pedantic set in the root `[workspace.lints]` and `clippy.toml`. `unsafe_code` is forbidden and `unreachable_pub` warns.
- The app package doesn't opt into `[workspace.lints]` yet. Workspace-wide fmt and clippy run in CI as information only (`continue-on-error`) until it does.

### Releases and code signing

`.github/workflows/release.yml` runs on every push to `master` and on manual dispatch. It runs `cargo test --workspace --all-targets`, builds `rustman-windows-x86_64.zip`, `Rustman-macos-universal.dmg` and `rustman-linux-x86_64.tar.gz` in parallel, and only when all of them pass does one job publish the GitHub release with the three files and their SHA-256 hashes in the notes. A failed run publishes nothing.

The version comes from `Cargo.toml`. If tag `v<version>` does not exist, the release is stable and marked latest; otherwise it is a pre-release `v<version>-build.<run number>`. Bump `Cargo.toml` to cut the next stable release. A manual dispatch with a version input always makes a stable release with that version.

Signing switches on by itself once its repository variable is set, and only for runs on `master`; until then the builds ship unsigned.

Windows uses Azure Artifact Signing (formerly Trusted Signing) through `azure/artifact-signing-action`, logging in with GitHub OIDC, so no client secret is stored. Set these repository **variables**: `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`, `AZURE_SIGNING_ENDPOINT` (the account's regional endpoint, for example `https://eus.codesigning.azure.net/`), `AZURE_SIGNING_ACCOUNT`, `AZURE_CERT_PROFILE`. The Entra app registration needs a federated credential for `repo:softcafeltd/rustman:ref:refs/heads/master` and the Artifact Signing Certificate Profile Signer role on the signing account. The job fails unless the signed `rustman.exe` is valid, timestamped and issued to SoftCafe.

macOS uses a Developer ID Application certificate and notarization with an App Store Connect API key. Set the repository **variable** `APPLE_TEAM_ID` and these **secrets**: `APPLE_CERT_P12_BASE64` (the exported `.p12`, base64-encoded), `APPLE_CERT_PASSWORD`, `APPLE_API_KEY_P8_BASE64` (the `.p8` key, base64-encoded), `APPLE_API_KEY_ID`, `APPLE_API_ISSUER_ID`. The job signs the app with the hardened runtime, signs the dmg, notarizes and staples it, and checks it with `spctl`. The temporary keychain and key files are deleted even when a step fails.

Linux builds are not signed.

## Decisions worth remembering

### The editor fork is vendored, the script engine is boa

- **`vendor/iced-code-editor`** is a snapshot (v0.3.13) of [LuDog71's widget](https://github.com/LuDog71FR/iced-code-editor), taken from the `iced-code-editor-rustman` fork that the upstream project maintained, copied into the repository and left out of the workspace. It carries Rustman's patches (text buffer and canvas performance, cursor, selection and theme fixes) and a trimmed iced feature set without `highlighter`, so `two-face` and its embedded syntax and theme assets aren't built. The editor highlights with syntect on pure Rust `fancy-regex`, so there is no oniguruma C dependency. Its `locales/` dir is load bearing for its i18n; its benches and the `criterion` dev-dependency were dropped. The root manifest depends on it by path.
- **Scripts run on [boa](https://github.com/boa-dev/boa)** (`boa_engine` from crates.io, pure Rust) through `rustman-js`. Postman scripts are JavaScript, so imported ones run unchanged, offline. The `pm` object and `expect` are a small JavaScript prelude over plain JSON in and an effects list out, not native objects; the hashes, HMACs and UUIDs behind `CryptoJS` and `require` are native Rust.

There are no git dependencies and no `[patch]` section, so a clean checkout builds without reaching GitHub. For a machine with no network at all, run `scripts/vendor.sh` (or `scripts/vendor.ps1`) once on a connected machine: it vendors the registry crates (about 1.1 GB, gitignored) into `vendor-crates/`, and `cargo --config .cargo/offline.toml build --release` then builds from them with the network off. Copy the folder along with the checkout. Keep it that way: no submodules, no git dependencies, no committed sibling path dependencies. A newer upstream editor has to be re-forked and copied into `vendor/` by hand, and no test pins the fork's API, so a re-fork that changes the `Style` fields or the `Message` type could break `ui/theme.rs` and the editor message wiring.

boa has a loop iteration limit and a recursion limit but no wall clock or memory cap, and a `Context` is not `Send`. So each script run gets its own thread with a 15 second deadline; a run that overruns is abandoned and reported as timed out, never waited on from the UI thread.

### Motion without idle work

Nothing ticks while the window is idle. App-level motion (the ~0.5 s launch splash in `ui/splash.rs` and the loading bar under the URL row) is redrawn by `window::frames()`, which `subscription.rs` asks for only while `AppState::is_animating` is true. Widget-level motion (the segmented control's pill in `ui/components/segmented.rs`, the sidebar collapse in `ui/widgets/animated_width.rs`) keeps its own `Tween` (`ui/animation.rs`) in widget state and calls `Shell::request_redraw` only until the tween lands. The sidebar animates only when it collapses or expands; a splitter drag follows the pointer at once.

### Large responses

A multi-megabyte response must not crash the UI, exhaust memory or freeze the editor.

- `ReqwestTransport` streams the body, decoding as it goes, and stops just past `SendOptions::body_limit` (10 MB) of decoded bytes, so a small compressed body that inflates to gigabytes is never held whole. A text body keeps that first 10 MB and `body_stored` is set, so the viewer can say the rest was cut off. A binary body past the limit keeps no bytes, and the viewer says the preview was skipped.
- Bodies are never pretty-printed on the async runtime; the UI does that on a blocking worker. The viewer pages through the body, and search covers the whole body held.
- The spreadsheet preview reads the first 200 rows and 26 columns of the first sheet.

Streaming the rest of an oversized body to disk and viewing it in windows is not started.

### Release profile

The release profile uses `opt-level = 'z'`, `lto = true`, `codegen-units = 1`, `strip = true` and `panic = "abort"`. With `panic = "abort"` there is no per-task isolation: a panic kills the whole process. So a fallible path returns an error instead of calling `.unwrap()`, and the parsers are fuzzed for panics.

### Not leaking the URL in errors

reqwest's top-level error message echoes the request URL, which can carry a secret, and hides the real failure. `rustman-http`'s `SendError` prints a short category (timeout, connection failed, too many redirects, and so on) with the deepest source in the error chain. That surfaces the real cause, like an invalid certificate, and skips reqwest's URL-bearing message.

### Env var expansion preview

The URL bar shows the expanded URL under the field, so you see what `{{variable}}` resolves to before you send. The preview and the wire both go through `rustman_core::template::resolve_url`, so they can't disagree.

### Scheme defaulting happens after substitution

A URL typed without a scheme (`api.example.com/x`) still gets one: `http://` for `localhost` and its subdomains, loopback, RFC 1918 and IPv6 unique-local addresses, `https://` otherwise. `resolve_url` does that after `{{var}}` expansion, not before.

The order is load bearing. A template like `{{API_BACKEND}}/graphql` has no literal scheme, so defaulting first prepends `https://`, and if the variable holds a full URL, substitution then adds a second one: `https://https://api.example.com/graphql`, which resolves a host named `https`. An env var may hold a bare host or a full URL, so only the expanded string can tell whether a scheme is missing. `resolve_url` is unit tested against both shapes.

## Known rough edges

- **`TabSnapshot::from` copies the request fields by hand.** `RequestTabState::to_request` is the one conversion for sending, saving and history, but the session snapshot still lists every field itself. A new field on `RequestTabState` has to be added there by hand, or it won't survive a restart.
- **The Save dialog always writes a new request.** It mints a fresh id, so saving an already saved tab through the dialog makes a copy and leaves the original where it was. Ctrl/Cmd+S on a saved tab updates it in place.
- **Startup does work it could defer.** A restored session builds every tab's code editors at boot, including tabs never opened, and the first editor's font fallback search and the syntect setup run on the UI thread.

## Feature status

| Feature | Status | Notes |
|---|---|---|
| HTTP methods | works | Full reqwest send path through `ReqwestTransport`. |
| Variables (`{{var}}`) | works | Single-pass, non-recursive replace, resolved from the active environment, then the collection's variables, then the globals. Applied to the URL, params, headers, auth fields, form fields, the JSON, Text or GraphQL body (query and variables), and WebSocket URLs. Whitespace inside the braces is ignored; an unknown name stays as written and is reported as undefined. Dynamic values such as `{{$guid}}` are generated locally. A variable may hold a bare host or a full URL (see "Scheme defaulting happens after substitution"). An environment variable switched off is kept with its value (`AppEnvironment::disabled`) but resolves as absent; secret names (`AppEnvironment::secret`) are masked in the UI. In SQLite the values stay in `environments.variables` and the flags are names in `environments.variable_flags`. |
| Bodies | works | JSON and GraphQL imply `application/json`, Text `text/plain`, XML `application/xml`, HTML `text/html`, JavaScript `application/javascript`, unless a header row or script sets `Content-Type`. Form URL-encoded sends its enabled text rows with `application/x-www-form-urlencoded`; Form data is always multipart. Binary sends one picked file, stored inline (base64) like form files, with its MIME type or `application/octet-stream`. Requests saved before these types existed hold `FormData`, which `BodyType::resolve_legacy` reads as multipart when an enabled row holds a file and URL-encoded otherwise; it is never written. |
| File upload (multipart) | works | The file is read (devices, FIFOs and oversized files refused), stored base64 on the field, and sent as a part with a Content-Type guessed from its extension. Fully in memory, no streaming. |
| Cookie jar | works | One in-memory `rustman_http::CookieJar` (reqwest's `CookieStore` trait over `cookie_store`) shared by every client the app builds, so cookies survive client rebuilds; the Cookies dialog lists and edits it. Nothing is written to disk. `rustman-cli` gives each run a private jar. |
| Auth (Bearer, Basic, API key, Cookie, JWT HS256) | works | Values go through `substitute()`. The Auth tab's header replaces a header row with the same name. |
| Server-Sent Events | works | `rustman_core::sse` parses the format. `ReqwestTransport::with_events` hands events to an `EventSink` while they arrive and drops the per-request timeout once the response has started; `EventSink::stop` ends the stream with what was kept as the body. Only the app's own send uses a sink (`app/request_ops.rs`); updates come back as `AppMsg::StreamUpdate`. The list is `state/message_log.rs` with `ui/message_log/`, meant for every live connection. `pm.response.events` is parsed from the body, so it also works in the runner and the CLI. |
| Socket.IO | works | `rustman_http::socketio` speaks Engine.IO v4 on top of `websocket::connect`: handshake, pings, namespaces, events and acknowledgements; long polling and binary attachments are not supported. Settings are `SavedRequest::protocol_options`, which every protocol besides HTTP shares and which is written only when used. In the app, `state/live.rs` holds a tab's `LivePanel` and `LiveSession` (dropping a session ends it), `app/update/live.rs` runs its events as one `Task::run` stream tagged with the session id, and `ui/live/` draws settings beside the message log. |
| gRPC | works | `rustman_http::grpc`: `GrpcClient` keeps one `tonic` channel per origin and the parsed descriptions for as long as the app's HTTP client lives; `connect.rs` opens the connection (TCP or TLS, also used by MQTT). `schema.rs` reads `.proto` files with `protox` or the files a server's reflection service sends (`reflection.rs`), and turns JSON into messages with `prost-reflect`; `template.rs` writes the example message. Calls go through `ReqwestTransport::with_grpc`, so runs, flows and load tests need nothing of their own. `HttpResponse.status` is the HTTP equivalent and `HttpResponse::code()` the gRPC code. Calls that stream (`stream.rs`) report to the same `EventSink` as Server-Sent Events: `StreamUpdate::Calling` brings the `Outbox` that sends typed messages, and dropping it ends the stream. Without a sink (runs, flows, load tests, the CLI) the typed message is the only one and the timeout is the deadline. Files with `edition` syntax are refused. No proxy. The test server (`rustman_testkit::grpc`) writes raw HTTP/2. |
| MQTT | works | `rustman_http::mqtt` runs its own loop over TCP or TLS (`session.rs`) and uses `rumqttc` only for packets and acknowledgement state (`v3.rs`, `v5.rs`): the client in `rumqttc` reconnects by itself, and its TLS features depend on an old `rustls-webpki` with open advisories. `tls.rs` builds the `rustls` configuration from the same `ClientOptions` as HTTP. No WebSocket transport and no proxy. |
| WebSocket | works | `SavedRequest.protocol` (`rustman_core::domain::protocol`) names the protocol a request was made for; HTTP is the default and is not written. Read it through `effective_protocol()`, which also makes a plain request with a `ws://` or `wss://` URL a WebSocket one. `Runner::run` refuses anything but HTTP. The panel then shows WebSocket mode. Events stream in over a subscription per connected tab; binary frames show as size and hex; the list keeps the newest 1,000 messages. The URL comes back with the session, but the connection doesn't. |
| Import cURL | works | Shell splitting for bash, Windows cmd and PowerShell, option grammar and flag handling in `rustman-formats` (`curl/`). Pasted into the URL bar, or Ctrl/Cmd+I from the clipboard. Unsupported options are reported as notes. Unit and fuzz tested. |
| Import HTTPie | works | Detected from the URL bar like cURL. |
| Import Postman v2.0/v2.1 | works | Folders, auth (including OAuth 2.0 access tokens and live inheritance from folders and the collection), raw (text, XML, JSON), URL-encoded, form-data with file fields, GraphQL, disabled rows, row descriptions, URL path variables, collection variables (with type and description), collection, folder and request scripts, and saved responses (imported as the request's examples, which export back as `response` entries; originalRequest and cookies are not kept). A request's scripts open in its Script tabs; collection and folder scripts and fields Rustman has no model for are kept and written back on export. Postman environment files import too. Digest and AWS Sigv4 auth import as their own types; Hawk and NTLM import as no auth, with a warning. |
| Import OpenAPI | works, partial | JSON or YAML, both offered by the file picker. No security scheme to auth mapping. |
| Export cURL | works | Method, URL, headers, cookies, body, and every auth type, shell escaped (bash quoting), in a copyable dialog. The command starts with `--location` when the request follows redirects (the default; **Follow redirects** in the request's Settings tab), and a HEAD request is written `--head`. `{{variables}}` filled in by default, or kept. A GET with a body stays a GET; a GraphQL body is exported compiled, with the Content-Type the app sends. Pinned per row by `crates/rustman-formats/tests/fixtures/curl_matrix.txt`. |
| Export Postman v2.1 | works | Folders, params (disabled ones too), headers, auth (with the parent auth blocks), bodies, variables, scripts at every level, and everything kept from the import. Cookie auth goes out as a `Cookie` header. Secrets, and current values of variables, are left out unless "Include secrets" is on. Environments export from their menu. |
| Export Rustman JSON | works | Lossless; one collection or all of them. Same "Include secrets" switch. |
| Git for collections | works | Source Control panel with manual commit, log, restore with a confirmation, branches with a safe checkout, working diff, multiple repos, and clone, fetch, pull and push through system git. Secrets stripped from commits and kept locally. SQLite stays the source of truth. |
| Git identity | works | Settings → Git override, else the repo's resolved git config. No hardcoded fallback. |
| Pre-request and test scripts | works | JavaScript with the Postman `pm.*` API. `rustman_core::script::prepare` and `run_tests` run the global script, then the collection's, each folder's from the outermost in, then the request's own, each on its own, off the UI thread (see Sending a request). Variables are expanded after the pre-request scripts. Results and the Console show in the Tests tab. |
| `pm.*` coverage | works, partial | `pm.environment`, `pm.collectionVariables`, `pm.variables` and `pm.globals` (the last two last for one run), `pm.request`, `pm.response`, `pm.test`, `pm.expect` (a chai-style subset), `pm.info`, `pm.iterationData` (read), `pm.execution.setNextRequest`/`skipRequest` (runner and CLI), `pm.cookies` (read), the legacy `postman.*`, `tests[...]` and `responseBody`, `console`, `btoa`/`atob`, `CryptoJS` (MD5, SHA family, HMACs, encoders) and `require` of `crypto-js` and `uuid`. Not available: `pm.sendRequest` (it would break the no-outbound-traffic guarantee), `jsonSchema`, `vault`, `visualizer`, cookie writes, `setTimeout`, `Buffer`, `URL`, and libraries such as lodash and moment. The full list is in `docs/plan/offline-postman.md`. |
| Command line runner | works | `rustman-cli run`; see the crate table. Not in the release archives yet. |
| Auth | works | None, Bearer, Basic, API key, Cookie, JWT, OAuth 2.0 (access token, plus "Get token" for the client credentials and password grants against a token URL the user enters), and inherit from the parent folder or collection. Nothing is fetched or refreshed automatically. |
| Content-Type suggestions | works | A header row named `Content-Type` offers a list of 29 common values. |
| Duplicate a request | works | "Duplicate" in a request's sidebar menu saves a copy into the same collection as `<name> copy` (numbered when taken), opens it, and starts a rename. `SavedRequest::duplicate_in` copies every field but the id. |
| Sent request view | works | The response's Request tab shows the last hop as it went on the wire: method, final URL, every header after Digest and SigV4 signing, and the body (text up to 64 KB, or a line naming the form's parts or the file). `ReqwestTransport` records it as `SentRequest` on `Response` and on `TransportError`, so a failure's details list the headers sent too. Credential headers (`CREDENTIAL_HEADERS`, `X-Amz-Security-Token`, and the API key header the auth added) are hidden until **Show credentials**; **Copy as HTTP** copies what is shown. `HttpResponse::sent` is `#[serde(skip)]`, so it never reaches history, the database or exports. |
| History panel | works | Sent requests newest first under Today, Yesterday, weekday or date headers. A filter field matches method, URL or status ignoring case (Esc clears it). Right-click an entry for **Open**, **Save to collection…** (opens it as an unsaved tab, then the Save dialog) and **Delete**, which goes through `HistoryStore::delete_history_entry` on the store thread. The store keeps the newest 100 entries. |

## Roadmap

Roughly in order of how much it matters to users. The user-facing version is [ROADMAP.md](../ROADMAP.md). This list is the implementation view plus internal work.

### 1. Flows

`rustman_core::flow` holds the model, `validate`, the edits (`flow/edit.rs`) and the engine: `flow::run` walks the graph over a `Batch`, so variables, scripts and auth work as in a collection run, and reports `FlowEvent`s. The editor is `src/ui/flows/` over `src/state/flows.rs`; `src/app/update/flows/edit.rs` is the only place that changes a flow, which is what makes undo and saving cover every edit.

Not done: recording browser calls straight into a flow. The capture proxy records them, and they can be saved to a collection and used in a flow from there.

### 2. Finish the git story

- Commit on save or delete, as an option.
- A `.gitignore` written at init.
- One file per request instead of one JSON file per collection, so reordering a request stops rewriting the whole file and two people editing different requests stop colliding.
- Conflict handling. A conflicting pull has to be resolved in a terminal today, and the app reads the result back.
- Stable ordering so commits stop churning when nothing really changed.
- Treat secrets in query params, which stripping leaves alone because a credential can't be told from a param's name.

### 3. More import and export

Map OpenAPI security schemes to auth. Then OpenAPI export. The in-app collection runner (`src/app/update/runner.rs`) and `rustman-cli run` share `rustman_core::batch`.

### 4. Variable scopes (mostly done)

Collection variables, globals (the `globals` table, `pm.globals`), dynamic values like `{{$guid}}`, path variables, warnings for undefined `{{names}}` (under the URL bar, over the response, and `rustman-cli --strict`) and `{{` completion exist. Still missing: recursive, deterministic resolution.

### 5. Per-request timeout (done)

`SavedRequest.timeout_ms`, edited in the request's Settings tab; `AppState::timeout_for` uses it when it is at least a second, else the global `default_timeout_ms`. The CLI does the same per request.

### 6. Grow the scripting engine

More of the Postman sandbox, in the order scripts need it: `pm.response.to.have.jsonSchema` and the rest of the CryptoJS ciphers (AES). Each is a change in `crates/rustman-js` (the prelude or `native.rs`), a test in `crates/rustman-js/tests/pm.rs`, and a line in the unsupported list in `docs/plan/offline-postman.md` when it lands.

### Hygiene

Put the app package on `[workspace.lints]` so CI's fmt and clippy can enforce it like the library crates, and defer the startup work listed under rough edges.
