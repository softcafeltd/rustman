# Changelog

All notable changes to Rustman are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project aims to follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html) from 1.0.

## [Unreleased]

### Added

- Secrets stay out of places they should not be. History keeps passwords, tokens, cookies and credential headers masked (**Settings > Security > Mask secrets in history**, on by default); opening an entry takes them from the saved request it was sent from, and says so when they have to be entered again. A request that would put a secret variable's value in the URL's query, or send an environment's secret to a host outside that environment's **Secrets go only to** list, is held until "Send anyway". Script logs show `••••••` in place of secret values, in the app, the runner and `rustman-cli`. An export made without secrets that still holds one, say typed into a body, asks before it is saved. Entries already in history are not changed.
- Protected environments. An environment's settings in the sidebar have a **Protected** switch and a color. While a protected environment is active, a band across the window names it, the environment chip takes its color, and sending anything but GET, HEAD or OPTIONS asks first, with "Don't ask for 10 minutes". A pre-request script that changes the method to one of those is stopped until confirmed. The collection runner and load tests against a protected environment, and "Send in two environments" for a request that can change data, stay disabled until "I understand this targets …" is ticked. `rustman-cli run` and `rustman-cli load` exit with status 2 unless given `--allow-protected`.
- Secrets are encrypted at rest. Every credential field (request and folder auth, cookie rows, credential headers, secret variables, and the same fields of open tabs) is sealed with XChaCha20-Poly1305 before it is written to `rustman.db`; the key is kept in the OS keyring (Windows Credential Manager, macOS Keychain, Secret Service). The first start copies the database to `rustman.db.pre-vault`, encrypts it, and deletes the copy at the next start. **Settings > Security** shows the status, shows and copies the recovery key, imports one on a new computer, and has **Require encryption**, which saves nothing when no keyring is available. Without a keyring, secrets stay unencrypted and the status bar says so. A wrong or missing key opens the data read-only. `rustman-cli` reads the same key; `--no-vault` refuses encrypted data.

## [0.5.0] - 2026-12-17

First changes by SoftCafe IT Solution Ltd since the fork from [rust-man-org/rustman](https://github.com/rust-man-org/rustman) at commit `d47e1df`.

### Added

- Flow engine groundwork: a flow is a graph of request, condition, delay, set-variables, for-each, script and stop nodes that runs over the same variables, scripts and auth as the collection runner. Flows are stored per collection in the database and as `flows/<id>.json` in a git repository. There is no editor yet; it arrives with the canvas.
- Environments side by side: **Send in two environments** (request row menu, or **Compare Two Environments** in the palette) sends the open request once in each environment, without scripts, and opens the diff of status, headers and body. **Matrix** in the Environments panel lists every variable against every environment; missing values show as a dash, secret values are masked, and editing a cell changes that environment.
- Multi-select in the collections tree: Ctrl/Cmd+click toggles a request, Shift+click selects the rows between, and a bar above the tree offers **Delete** (one **Undo** brings every request back), **Duplicate**, **Move to…**, **Run**, **Export**, **Inherit auth**, and **Set header** or **Remove header** for the whole selection. Dragging a selected row moves all selected rows. Run needs the selection to be in one collection.
- Find and replace across the workspace (**Ctrl+Shift+F** or **Find Across Workspace** in the palette): searches names, URLs, params, headers, path variables, bodies, GraphQL variables, scripts and descriptions of every collection or one, as literal text or a regex, with match case and whole word. Each match has a checkbox; **Replace selected** writes them in one transaction and **Undo last replace** puts every changed request, folder and collection name back. Credential headers and auth fields are never searched or changed.
- Retries and saved runs: a request's Settings tab has a **Retry** section (up to 10 retries, a fixed or doubling delay, and which failures count: no response, 5xx, 429). A `Retry-After` header of up to 60 seconds replaces the delay; scripts run once, on the last attempt's response. It applies to Send, the collection runner and `rustman-cli run`, and runner rows show tries as `2/3`. Every finished collection run is kept in the local database (migration 11, the newest 50 per collection) with its environment and data rows; **Past runs** in the runner opens one, and **Run failed again** repeats exactly its failures. A request that never retries writes no `retry` field, so saved files are unchanged.
- Reports: `rustman-cli run --reporter table|json|junit|html --out FILE` (repeatable) writes JUnit XML, a self-contained HTML page (inline styles, no script, nothing loaded from outside) or JSON, one test suite per collection; the runner's **Save report** buttons write the same three. Secret-looking query values (`token`, `api_key`, `password`, ...) are masked in every report. `docs/github-action.md` shows a workflow.
- Baselines in the collection runner and `rustman-cli run`: **Baseline: Record responses** keeps each response of a saved request (status, content type, body, and optionally headers) per environment, and **Compare with recorded** fails a request whose response differs, showing the changed lines, headers and status, with a `=` or `≠` mark on each row and **Accept this response as the baseline** to take a change in. A collection keeps lists of body paths (`$.id`, `$.items[*].updatedAt`) and headers to leave out of the comparison; `Date`, `Set-Cookie`, `Content-Length`, request ids and credential headers are never compared. Baselines live in the local database only (migration 10) and never go to the git store. CLI: `--baseline record|check` and `--baseline-env`, for collections saved in the app.
- JSON Schema checks: `pm.response.to.have.jsonSchema(schema)`, `tv4` and `ajv` through `require()`, and a no-code **Body matches JSON Schema** check. Failures name the JSON pointer of each wrong value. Local `$ref` and `$defs` work; a remote `$ref` is one error and nothing is fetched.
- API specs and contract checks: attach an OpenAPI 3 or Swagger 2 file (JSON or YAML, up to 10 MiB) to a collection from its menu, **API spec…**. Every response to a request of that collection is then checked for a declared path and method, a declared status, the content type and the JSON body schema, as tests named `contract: <reason>` in the app, the collection runner and `rustman-cli run` (`--spec FILE` to give one, `--no-contract` to skip). The spec is stored in the database (migration 9) and in the git store under `specs/`.
- `pm.sendRequest(request, callback)` in pre-request and test scripts, in the app, the runner and `rustman-cli run`: a URL or a Postman-shaped request with raw, urlencoded or form-data body, the response read like `pm.response`. It uses the app's client (TLS, proxy, cookies), allows 20 calls per script inside the 15 second limit, lists each call in the console and writes nothing to history.
- Flow control in scripts: `pm.execution.setNextRequest`, `postman.setNextRequest` and `pm.execution.skipRequest` work in the collection runner and `rustman-cli run`. A jump goes to the first request with that name or id, `null` ends the run, and a run stops with an error after ten times its request count. A skipped request is listed as skipped and nothing is sent.
- The code generation dialog colours the generated code for the picked language, with the same theme and line numbers as the body editor. The code can be selected and scrolled but not edited.
- Cookies dialog (Settings, Network: **Manage cookies…**; the response's Cookies tab; "Manage Cookies" in the command palette): every cookie the app holds, by domain, with its value, path and expiry. Add, edit or delete one cookie, delete a domain's cookies, or clear them all; changes apply to the next request. Cookies stay in memory and survive network setting changes until the app closes. It replaces the **Clear cookies** button. `rustman-cli` is unchanged.
- A filter field at the top of the Collections panel: requests whose name or URL contains the text show under their folders and collections, opened; the rest are hidden. Esc or the clear button brings the tree back exactly as it was. Rows can't be dragged while the filter is on.
- **Duplicate** in the folder and collection menus: a deep copy (folders, requests, examples, scripts, auth, variables) under fresh ids, named `<name> copy` and opened for renaming. **Save as…** in the request's "…" menu and the command palette saves the tab as a new request and moves the tab to it; the original is left as it was.
- Environments: switch a variable off without deleting it (it then resolves as undefined everywhere, scripts included), mark it secret (shown as dots with a show/hide button, also in the variable hover card), and **Duplicate** an environment. Postman environment import keeps disabled and `secret` variables instead of dropping or flattening them, and export writes both back; **Export…** leaves secret values out and **Export with secrets…** keeps them. Inline creation from the hover card can now mark an environment variable secret.
- History: a filter field (method, URL or status), and a right-click menu on each entry with **Open**, **Save to collection…** and **Delete**.
- Right-click a tab for **Close**, **Close other tabs**, **Close tabs to the right**, **Close all tabs** and **Duplicate tab** (an unsaved copy of the draft). Tabs without unsaved edits close at once; the rest are discarded only after one question. "Close Other Tabs" and "Close All Tabs" are also in the command palette.
- **Request** tab in the response pane: the request exactly as it went out, after variables, scripts and auth signing, with credential headers hidden until **Show credentials**, and **Copy as HTTP**. A failed send lists the headers it sent in its details. Nothing of it is saved.
- **Follow redirects** switch in a request's Settings tab. Off returns a 3xx response as it is, with its `Location` header, so a login redirect can be inspected. It round-trips as Postman `protocolProfileBehavior.followRedirects`, and a cURL export writes `--location` only when it is on.
- Body types: **Form URL-encoded**, **Form data** (always multipart), **Binary** (a file sent as the whole body), and **XML**, **HTML** and **JavaScript** raw bodies with their own highlighting and implied `Content-Type`. They import and export through Postman (`urlencoded`, `formdata`, `file`, raw languages), cURL (`--data-urlencode`, `-F`, `--data-binary @file`), OpenAPI request bodies, and every code generator.
- Release on every push to `master`: the release workflow runs the tests, builds Windows, macOS and Linux, and publishes one release with three downloads and their SHA-256 hashes in the notes. A new `Cargo.toml` version makes a stable release; other pushes make a pre-release. Windows builds are signed with Azure Artifact Signing and macOS builds are signed and notarized once the company's signing credentials are configured.
- Saved examples and response diff: **Save as example** in the response header keeps a response with its request (Examples tab; at most 20 per request, 1 MB each), **Compare** shows the current response against the previous one or an example as a line diff with an optional **JSON normalised** view that ignores key order. Set-Cookie and Authorization headers are dropped and token-like values blanked before an example is stored. Examples go into Git commits and exports and round-trip as Postman `response` entries.
- Digest and AWS Signature Version 4 auth, on requests, folders and collections: the Digest answer (MD5, MD5-sess, SHA-256, SHA-256-sess, `auth` and `auth-int`) is built when the server challenges, and SigV4 signs the final request with the time of sending, checked against the RFC 2617, RFC 7616 and AWS test vectors. They import and export as Postman `digest` and `awsv4`, export as cURL `--digest` and `--aws-sigv4`, and their secrets stay out of Git.
- Data-driven runs: a CSV or JSON data file in the collection runner and `rustman-cli run --data FILE -n COUNT`. Each row's columns are variables for that pass, and `pm.iterationData`, `pm.info.iteration` and `pm.info.iterationCount` read them in scripts.
- Code generation (Ctrl/Cmd+Shift+E, the request menu, the command palette): the request as JavaScript (fetch, axios), Python, Go, Rust, Java, C#, PHP or cURL, with auth, form and multipart bodies, and **Keep {{variables}}**.
- No-code checks and "save from response" rows on every request (Checks tab). They run natively in the app, the runner and `rustman-cli`, work with scripts off, and export to Postman as a generated test script.
- JSONPath filter for JSON responses (Ctrl/Cmd+J): a filter bar over the body with `$`, names, indexes, negative indexes, slices, wildcards, recursive descent and `[?(@.key op value)]` filters, a match count, and copy path for a single match.
- Offline-first lockdown: no self-update, no code that opens a browser, no outside hosts. `tests/offline_guard.rs` fails the build if an outside host, a git dependency or an updater or telemetry crate appears, and `docs/SECURITY_AUDIT.md` records the review.
- Collection variables with type and description, global variables (Environments, Globals), dynamic variables such as `{{$guid}}`, URL path variables and `{{` completion.
- Warnings for undefined `{{variables}}` under the URL bar and over the response, and `--strict` in `rustman-cli`.
- `{{variable}}` colouring in every field, a hover card showing a variable's value and source, in-place editing, and inline creation of a missing variable in the environment, the collection or globals.
- Lossless Postman v2.1 import and export: variables, scripts at every level, inherited auth, row descriptions, and fields Rustman has no model for. Postman environment import and export.
- JavaScript pre-request and test scripts with the Postman `pm.*` API on the pure-Rust `boa` engine, run off the UI thread with a 15 second deadline and no file or network access. Global, collection and folder scripts, `require('crypto-js')` and `require('uuid')`, a scripts dialog for collections and folders, and in-app script help with insertable examples.
- Auth parity: OAuth 2.0 (access token, and **Get token** for the client credentials and password grants), JWT, and live inheritance from folders and the collection.
- cURL export parity, pinned by a round-trip matrix.
- Collection runner in the app, sharing its engine with `rustman-cli run`.
- Network robustness: a per-request timeout, a custom certificate authority, a client certificate for mutual TLS, and a proxy with a skip list. CLI flags `--cacert`, `--cert`, `--key`, `--proxy` and `--no-proxy`.
- Project documents: `NOTICE.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `GOVERNANCE.md`, `ROADMAP.md`, and GitHub issue and pull request templates.

### Changed

- Apple Dark and Apple Light themes in the macOS style, and an **Automatic** appearance (Settings, Appearance) that follows the system between them. A fresh start uses Automatic; a saved theme choice is kept.
- Request and response tabs are a segmented control with a sliding pill; status and method labels are tinted pills; the URL field, method menu and Send are capsules, and the URL field shows a 1.5 px accent ring while focused. The sidebar has its own surface and slides when collapsed or expanded.
- The Body tab shows its modes as a row of radio buttons (none, form-data, x-www-form-urlencoded, raw, binary, GraphQL), with the raw language (Text, JavaScript, JSON, HTML, XML) picked next to "raw" and Beautify on the right. The open-request tabs show the active one as a raised rounded card.
- Code editors colour XML and HTML tags and attributes, JavaScript keywords and comments from the theme, not only JSON.
- A short logo splash at launch (about half a second, click to skip), and the loading bar now runs under the URL row. Animations only draw while they run, so an idle window stays idle.
- The second script editor is labelled **Post-response** instead of **Test**.
- The `js-scripts` cargo feature gates the JavaScript engine; builds without it fail scripts with a clear message.
- The Linux application id, the desktop entry and the macOS bundle identifier are now `com.softcafesolution.rustman`. On Linux, run `packaging/linux/install-desktop-entry.sh --uninstall` from the old release before installing the new one to remove the previous entry.
- The crate metadata, the Windows executable's company name and the documentation now name SoftCafe IT Solution Ltd as maintainer. Upstream copyright is kept in `LICENSE`.

### Removed

- The self-updater and every code path that opened a link in the browser.
- The start screen's **Try a sample request**, which sent a request to a host the user had not entered.
- The upstream Discord invitation and project website links.
- Release downloads for Windows arm64 and Linux arm64, the macOS `.tar.gz`, and the separate `SHA256SUMS` file: each release now has three files, with their hashes in the release notes.

### Fixed

- Saving a request no longer deletes and re-inserts its database row, which would have removed its recorded baselines.
- Opening or closing a dialog no longer replays the main window's entrance animations or resets its scroll positions.
- A form-data body with text fields only was sent URL-encoded. Form data is now always multipart; requests saved before this change keep the encoding they were sent with.
- Dependency advisories in `zip`, `zstd`, `quinn`, `cookie`, `url` and `libsqlite3-sys` and others, by updating the lockfile and moving to `calamine` 0.39, `rusqlite` 0.41 and `zip` 9.

### Security

- Git dependencies were removed: the editor fork is vendored under `vendor/` and the build needs no network access to GitHub.

## [0.4.0] - upstream

Released by the upstream project as the UI overhaul, and the base of this fork.

- A new interface: underline tabs, one URL field with the method inside it, response status, time and size in the response tab bar, a grouped command palette, and Settings as a page with eight themes.
- About 115 bug fixes, from cURL paste and Postman import to Git and data safety.
- Faster opening of requests and history entries, and background session saving.
- Safer Git: tokens and passwords stay out of commits, and a branch switch, pull or restore no longer discards edits.
- `rustman-cli run`, a command line runner for collections.

[Unreleased]: https://github.com/softcafeltd/rustman/compare/d47e1df...HEAD
[0.4.0]: https://github.com/rust-man-org/rustman/commit/1a13f40
