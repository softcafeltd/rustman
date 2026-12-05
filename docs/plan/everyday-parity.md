# Plan: everyday Postman parity

> Living document. Update the status of each phase as work lands. Legal status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`.
> A phase cannot be marked `DONE` until every exit-criteria box in it is ticked.
> Task IDs are stable once published; do not renumber.

Location: `docs/plan/everyday-parity.md`.

Last updated: 2026-12-05
Overall: 9 / 9 phases done (Tracks E1 and E2 complete)
Next: the manual smoke checklist below, then merge `dev` into `master`.

## Progress dashboard

### Track E1: Tier 1 (most common, robustness)

| Phase | Name | Status | Blocks other work | Depends on | Commit |
|---|---|---|---|---|---|
| E1 | Body types: multipart vs URL-encoded, binary, XML/HTML/JavaScript | DONE | none | G1, G2 | `0eada0c` |
| E2 | Follow-redirects switch per request | DONE | none | G1 | `1083f17` |
| E3 | "Request" tab: what was actually sent | DONE | none | G1 | `611198a` |
| E4 | Tab menu: close others / to the right / all, duplicate | DONE | none | G1 | `feb7dc0` |
| E5 | History: filter, delete one, save to collection, date groups | DONE | none | G1 | `846fa9c` |

All Track E1 and E2 commits are on `dev`, not yet merged to `master`.

### Track E2: Tier 2

| Phase | Name | Status | Blocks other work | Depends on | Commit |
|---|---|---|---|---|---|
| E6 | Environments: duplicate, enable/disable a variable, secret values | DONE | none | G1, G2 | `ceedca6` |
| E7 | Duplicate folder and collection, "Save as" | DONE | none | G1 | `dc1622d` |
| E8 | Filter box over the collections tree | DONE | none | G1 | `de4772e` |
| E9 | Cookie manager | DONE | none | G1, G3 | `f50c19e` |

Order of work: E1, E2, E3, E4, E5, then E6 to E9. Phases are independent; each lands as its own commit.

### Gates

| Gate | Condition | Status |
|---|---|---|
| G1 | Plan approved by maintainer | met (2026-12-04) |
| G2 | Golden fixture diffs for E1 and E6 reviewed; legacy copies kept | E1 met (2026-12-05, `legacy/saved_request_variants_2026_12_e1.json`); E6 met (2026-12-05, `legacy/environments_2026_12_e6.json`) |
| G3 | `cargo deny check` passes with `reqwest_cookie_store` added | met (2026-12-05): no new crate; `cookie_store` 0.22, already in the tree through reqwest, is now a direct dependency of `rustman-http`; `advisories ok, bans ok, licenses ok, sources ok` |

## Context

Rustman already covers the deep Postman features: scripts, runner with data files, OAuth 2.0/Digest/SigV4, code generation, examples and diff, JSONPath, git, variables in every field. What is missing are the small actions a Postman user reaches for every day, plus one encoding bug. Closing these makes the app feel complete and dependable in daily use.

### Audit findings

Already present (do not rebuild): tabs with an unsaved-changes confirm; Ctrl+T/W/P/E/I/J/F, Ctrl+Enter send, Ctrl+S save (`src/app/subscription.rs:232-300`, `src/ui/widgets/key_guard.rs:112`); drag reorder in the sidebar; duplicate, rename, delete with undo for requests; bulk edit of params and headers; response search, save to file, copy, cookies, headers, tests and diff; history open and clear; command palette search over requests and history (`src/ui/command_palette/search.rs`); environment create/delete/rename/export; global TLS options, proxy, CA, client certificate; per-request timeout.

Gaps:
- **Fixed in E1.** **Bug: a form-data body without files goes out URL-encoded.** `crates/rustman-http/src/request.rs:125-141` uses `builder.form()` unless a field holds a file. A Postman `formdata` request with text fields only reaches the server as `application/x-www-form-urlencoded`. The user cannot choose. `BodyType` (`crates/rustman-core/src/domain/request.rs:69-75`) is None/Json/Text/FormData/GraphQL.
- **Fixed in E1.** No binary (file) body; no XML, HTML or JavaScript raw body: `Text` always implies `text/plain`.
- **Fixed in E2.** Redirects are always followed (`crates/rustman-http/src/redirect.rs`); a 302 login flow cannot be inspected.
- **Fixed in E3.** What was really sent (after auth, scripts and variables) is invisible; failures show only the request line (`src/state/response_view.rs:11-30`, `:173`).
- **Fixed in E4.** No tab context menu: close others, close to the right, close all, duplicate tab.
- **Fixed in E5.** History offers only open and clear (`src/ui/sidebar/history/mod.rs:35`, `:102`; store has `clear` only, `crates/rustman-store/src/history.rs:139`).
- Environment variables are a plain `HashMap<String, String>` (`crates/rustman-core/src/domain/environment.rs:9-14`): no enabled flag, no secret, no duplicate. Postman environment import loses `type` (noted in `docs/plan/offline-postman.md` G2).
- Duplicate exists for requests only (`src/ui/sidebar/collections/menu.rs:77-88`); no "Save as".
- No filter box over the collections tree.
- Cookies: only "Clear cookies" (`docs/plan/usability-round.md` D33); the reqwest jar is opaque (`crates/rustman-http/src/client.rs:88`).

## Decisions log

| # | Decision | Rationale | Status |
|---|---|---|---|
| 1 | Scope: Tier 1 (E1-E5) then Tier 2 (E6-E9) | Maintainer choice | AGREED |
| 2 | E1 changes the saved format; affected goldens are copied to `legacy/<name>_2026_12_<phase>.json` (E1 wrote `saved_request_variants_2026_12_e1.json`) and re-blessed | Maintainer choice; follows the golden procedure in `CLAUDE.md`; the phase suffix keeps the E1 and E6 copies apart | AGREED |
| 3 | Cookie manager is Tier 2 (E9), last | Maintainer choice | AGREED |
| 4 | `FormData` now always means multipart; new `UrlEncoded` variant | Matches Postman's two modes; removes the guess that caused the bug | AGREED |
| 5 | Existing stored `FormData` requests keep their encoding: read as `UrlEncoded` unless an enabled row holds a file (read-time, no migration; see E1.2) | No silent behaviour change for current users | AGREED |
| 6 | Raw languages are new `BodyType` variants (`Xml`, `Html`, `JavaScript`), not a separate language field | One enum, one dropdown, smallest change | AGREED |
| 7 | Binary body stores the file inline (base64), like form-data files, with the same size limits | Reuses existing file handling and its safety checks | AGREED |
| 8 | `follow_redirects: Option<bool>` on the request, `None` = follow; no global setting | Per-request is what Postman users toggle; default keeps saved files unchanged | AGREED |
| 9 | The sent-request snapshot comes from the transport (final hop, after Digest/SigV4) and is never persisted (`#[serde(skip)]`) | Shows the truth; keeps secrets out of history and goldens | AGREED |
| 10 | Sensitive headers in the Request tab are masked with a reveal toggle | Screen-sharing safety | AGREED |
| 11 | Closing several tabs asks once ("Discard N unsaved tabs?") | One prompt per action, not per tab | AGREED |
| 12 | Environment flags live in a new `variable_flags` JSON column (SQLite migration in `crates/rustman-store/src/schema.rs`); `variables` stays a map | Keeps old data and code paths intact; reverses `variable-everywhere.md` D53 | AGREED (2026-12-05) |
| 13 | Store migrations follow the project's existing chain in `schema.rs`, not Flyway files | Embedded SQLite with an established `user_version` chain | AGREED (2026-12-05) |
| 14 | Cookies stay in memory for the session; no cookie file on disk | Same as today; no session secrets written to disk | AGREED (2026-12-05) |

## Phase E1: Body types

Status: DONE · Blocks: none · Depends on: G1, G2 · Est: 2-3 days

- [x] E1.1 `BodyType`: add `UrlEncoded`, `Binary`, `Xml`, `Html`, `JavaScript`. `SavedRequest`: add `binary_file: BinaryFile` (`file_name`, `file_data` base64, `mime_type`), `#[serde(default, skip_serializing_if = "BinaryFile::is_empty")]`. The multipart variant is named `Multipart`; `FormData` stays readable as the legacy name.
- [x] E1.2 Legacy conversion (decision 5): stored `FormData` bodies with no file field must keep sending as `UrlEncoded`, in SQLite, the git store and Rustman JSON alike. Resolved without a SQLite migration. Pre-E1 data is the only data that holds `FormData`, so `BodyType::resolve_legacy` maps it at read time (`Request::from`, `SavedRequest::effective_body`, tab load, Postman export): `Multipart` when an enabled row holds a file, else `UrlEncoded`, exactly what the old transport chose. `FormData` is never written again. Pinned by `pre_e1_form_requests_keep_the_encoding_they_were_sent_with` on `legacy/saved_request_variants_2026_12_e1.json`.
- [x] E1.3 `rustman-http`: `FormData` always multipart, `UrlEncoded` always `form()`, `Binary` sends the decoded bytes. Implied Content-Type: `application/x-www-form-urlencoded`, file MIME or `application/octet-stream`, `application/xml`, `text/html`, `application/javascript`; a header row or script still overrides.
- [x] E1.4 Wire tests in `crates/rustman-http/tests/wire.rs`: multipart with text only, URL-encoded, binary, each raw type's Content-Type.
- [x] E1.5 UI `src/ui/request/body.rs`: body type dropdown gains the new entries; `UrlEncoded` reuses the form table without the file toggle; `Binary` shows a file picker (reuses `FormFieldPickFile` flow and its refusal of devices, FIFOs and oversized files); XML/HTML/JavaScript use the code editor with matching highlighting where the vendored editor supports it, plain otherwise.
- [x] E1.6 Variable colour/hover (X2) works in URL-encoded rows.
- [x] E1.7 Postman import/export: `urlencoded`, `formdata` (always multipart), `file` (imported without data, with a "pick the file again" warning), `raw` with `options.raw.language` xml/html/javascript.
- [x] E1.8 cURL import/export: `--data-urlencode`, `-F`, `--data-binary @file` (import notes the path, no file read), `-H Content-Type` per raw type. Update `crates/rustman-formats/tests/fixtures/curl_matrix.txt`.
- [x] E1.9 Code generation: all 9 languages for URL-encoded, multipart text-only, binary and the raw types; extend `crates/rustman-formats/src/codegen/tests.rs`.
- [x] E1.10 OpenAPI import maps `application/x-www-form-urlencoded`, `multipart/form-data`, `application/octet-stream`, XML request bodies.
- [x] E1.11 `rustman-cli` and runner pick up the new types (shared `rustman_core` path); no separate CLI test: the CLI sends through the same `Request::from` and `ReqwestTransport` path the wire tests cover.
- [x] E1.12 Golden update per decision 2; review fixture diff (G2).
- [x] E1.13 Docs: `docs/DEVELOPMENT.md` Bodies row, `CHANGELOG.md` (Fixed: form-data sent URL-encoded; Added: body types).

Exit criteria:
- [x] A text-only form-data request reaches a test server as `multipart/form-data`.
- [x] A pre-E1 database and a pre-E1 git collection load, and their form requests send exactly as before.
- [x] Postman, cURL and codegen round-trip tests pass for every new type.
- [x] `cargo test --workspace --all-targets` and `cargo test --no-default-features -p rustman -p rustman-cli` pass; fmt and clippy clean for touched crates. (Two tests fail on the maintainer's machine before and after Track E1; see Verification.)

## Phase E2: Follow-redirects switch

Status: DONE · Blocks: none · Depends on: G1 · Est: 0.5 day

- [x] E2.1 `SavedRequest.follow_redirects: Option<bool>` (decision 8); tab state and session snapshot carry it; `ResolvedRequest.follow_redirects` hands it to transports and exporters.
- [x] E2.2 `rustman-http` redirect loop returns the first response when off; the response header line still shows the `Location`.
- [x] E2.3 Request Settings tab (`src/ui/request/settings.rs`): "Follow redirects" checkbox. Turning it back on stores `None`, so the saved file returns to its old shape.
- [x] E2.4 Postman `protocolProfileBehavior.followRedirects` imported into the field and written back (not duplicated in passthrough); cURL export adds `--location` only when on; cURL import keeps the default (follow) with or without `-L`, so pasted commands behave as before. Code generators keep their libraries' defaults.
- [x] E2.5 Wire test: 302 with switch off returns 302; on follows.
- [x] E2.6 `CHANGELOG.md`.

Exit criteria:
- [x] Wire test passes for both states.
- [x] Saved requests without the field are unchanged on disk (goldens untouched).

## Phase E3: "Request" tab

Status: DONE · Blocks: none · Depends on: G1 · Est: 1 day

- [x] E3.1 `rustman-http` returns a `SentRequest` (method, final URL, header list, body summary: text up to the viewer limit, or "multipart: N parts", or "binary: name, size") built from the final reqwest request of the last hop; on `HttpResponse` with `#[serde(skip)]` (decision 9). Headers are those on the reqwest request; connection headers hyper adds itself (`Host`, `Content-Length`) are not listed.
- [x] E3.2 Failures that reached the transport carry the snapshot too (`TransportError::sent`; the failure card's details list the headers, masked); with no snapshot the Request tab says "Nothing was sent."
- [x] E3.3 Response tab `Request` (`ResponseTab`, `src/ui/response/tabs.rs`): method + URL line, headers table, body preview, Copy as raw HTTP.
- [x] E3.4 Mask `Authorization`, `Proxy-Authorization`, `Cookie`, and the request's API-key header by default; one reveal toggle (decision 10). Also masked: `X-Api-Key`, `Api-Key`, `X-Auth-Token` (`CREDENTIAL_HEADERS`) and `X-Amz-Security-Token`.
- [x] E3.5 Unit test: Bearer, Digest and SigV4 headers appear in the snapshot; masked by default.
- [x] E3.6 `CHANGELOG.md`.

Exit criteria:
- [x] Snapshot matches the raw bytes seen by the wire test server.
- [x] Nothing new is written to SQLite or exports (goldens untouched).

## Phase E4: Tab menu

Status: DONE · Blocks: none · Depends on: G1 · Est: 0.5-1 day

- [x] E4.1 Right-click on a tab opens a menu (`MenuId::Tab(index)`, since `MenuId` is `Copy`; the items carry the tab id, and any click dismisses the menu): Close, Close others, Close to the right, Close all, Duplicate tab.
- [x] E4.2 Batch close: clean tabs close at once; if any are unsaved, one confirm "Discard N unsaved tabs?" (decision 11), reusing the existing close-confirm dialog (`AppState::close_confirm_tabs` replaces the single id).
- [x] E4.3 Duplicate tab opens an unsaved copy of the tab's current draft next to it.
- [x] E4.4 Commands in the palette: "Close Other Tabs", "Close All Tabs" (`src/ui/command_palette/commands.rs`).
- [x] E4.5 Reducer tests for each action, including unsaved tabs and the active tab moving correctly.
- [x] E4.6 `CHANGELOG.md`.

Exit criteria:
- [x] No unsaved draft is lost without the confirm.
- [x] Session autosave restores the remaining tabs.

## Phase E5: History

Status: DONE · Blocks: none · Depends on: G1 · Est: 1 day

- [x] E5.1 Store: `delete_history_entry(id)` on the `HistoryStore` port, through `StoreThread`.
- [x] E5.2 Filter box at the top of the History panel: matches method, URL and status, case-insensitive; Esc clears (through the global Escape handler while the History panel is shown).
- [x] E5.3 Group headers Today / Yesterday / date. Already present before E5 (`ui/sidebar/history/model.rs`, `day_label`); kept, and the filter applies inside the groups.
- [x] E5.4 Row menu: Open, Save to collection (opens the entry as a tab, then the existing `SaveDialog`), Delete.
- [x] E5.5 Tests: store delete, filter matching, grouping by local date (grouping tests predate E5: `days_are_labelled_relative_to_today`, `each_new_day_gets_one_header`).
- [x] E5.6 `CHANGELOG.md`.

Exit criteria:
- [x] Deleting one entry leaves the rest and survives restart.
- [x] Saving from history creates a normal saved request.

## Phase E6: Environments

Status: DONE · Blocks: none · Depends on: G1, G2 · Est: 1-1.5 days

- [x] E6.1 Migration: `environments.variable_flags TEXT NOT NULL DEFAULT '{}'` (decision 12). `AppEnvironment` gains `disabled: BTreeSet<String>` and `secret: BTreeSet<String>` with serde defaults. Landed as `disabled: HashMap<String, String>` (see Deviations); the column holds `{"disabled": [names], "secret": [names]}` and every value stays in `variables`.
- [x] E6.2 Resolution and `pm.environment` skip disabled variables (same as an absent one); undefined-variable warnings treat them as undefined.
- [x] E6.3 UI: per-variable enabled checkbox and secret toggle; secret values masked with reveal; hover card (V1) shows secret values masked.
- [x] E6.4 Environment menu: Duplicate (name `<name> copy`, numbered when taken).
- [x] E6.5 Postman environment import/export maps `enabled` and `type: secret` (closes the loss noted in `offline-postman.md` G2). Secret values follow the "Include secrets" switch.
- [x] E6.6 Inline create (X3): the Secret toggle now also works for the Environment target (reverses D53).
- [x] E6.7 Goldens per decision 2; tests for migration on an old database, resolution, import/export.
- [x] E6.8 `CHANGELOG.md`, `docs/DEVELOPMENT.md` Variables row.

Exit criteria:
- [x] An old database migrates with all variables enabled and none secret.
- [x] A disabled variable never reaches a sent request.

## Phase E7: Duplicate folder and collection, "Save as"

Status: DONE · Blocks: none · Depends on: G1 · Est: 1 day

- [x] E7.1 Deep copy with new ids for folders, requests, examples, scripts, auth and variables (`<name> copy`, numbered); reuse `SavedRequest::duplicate_in`. Landed as `app::tree::with_fresh_ids` / `remint_group`, lifted from the import-as-copy path (`import/clash.rs`), which now uses them too; passthrough entries are copied for a folder copy (`Passthrough::copy_entries`) and moved for a collection copy.
- [x] E7.2 "Duplicate" in the folder and collection menus.
- [x] E7.3 "Save as…" in the request tab: opens `SaveDialog` and saves a copy; the tab then points at the copy.
- [x] E7.4 Tests: copied tree has no shared ids; git store writes the new collection as its own file.
- [x] E7.5 `CHANGELOG.md`.

Exit criteria:
- [x] Editing the copy never changes the original.

## Phase E8: Collections filter

Status: DONE · Blocks: none · Depends on: G1 · Est: 0.5 day

- [x] E8.1 Filter box at the top of the Collections panel; matches request name and URL, case-insensitive.
- [x] E8.2 Matching requests show with their ancestors expanded; non-matching hidden; drag reorder disabled while filtering.
- [x] E8.3 Esc or the clear button restores the previous expand state.
- [x] E8.4 Tests on the tree model (`src/ui/sidebar/collections/model.rs`), in `src/app/update/sidebar/tree/tests.rs`.
- [x] E8.5 `CHANGELOG.md`.

Exit criteria:
- [x] Filtering 1,000 requests stays responsive (measured once, noted here). 2026-12-05, debug build: 2.5 ms per keystroke to rebuild the rows (`filtering_a_thousand_requests_stays_fast`, which fails above 50 ms).

## Phase E9: Cookie manager

Status: DONE · Blocks: none · Depends on: G1, G3 · Est: 1.5 days

- [x] E9.1 Replace `cookie_store(true)` with a shared `reqwest_cookie_store::CookieStoreMutex` (version matched to reqwest's `cookie_store`); run `cargo deny check` (G3) and the offline guard. Landed as `rustman_http::CookieJar`, implementing reqwest's `CookieStore` over `cookie_store` directly (see Deviations); `ClientOptions::cookies` hands it to the client.
- [x] E9.2 Cookies dialog (from the response Cookies tab and the palette): domains list, cookies per domain with name, value, path, expiry, secure, HttpOnly.
- [x] E9.3 Add, edit, delete one cookie, delete a domain, clear all (replaces today's "Clear cookies").
- [x] E9.4 Cookies stay in memory only (decision 14); `rustman-cli` unchanged.
- [x] E9.5 Tests: a Set-Cookie from the wire server appears; an edited cookie is sent on the next request; a deleted one is not.
- [x] E9.6 Update `usability-round.md` D33 as superseded; `CHANGELOG.md`, `NOTICE.md` if the crate needs it (it does not: no new crate).

Exit criteria:
- [x] `cargo deny check` passes.
- [x] Cookie edits take effect on the next send without restarting.

## Deviations and known limits

Recorded so they are not mistaken for gaps later.

| Phase | Planned | What landed | Why |
|---|---|---|---|
| E1 | SQLite migration for legacy `FormData` (E1.2) | Read-time mapping via `BodyType::resolve_legacy` | Same result for every store, no schema change, nothing to roll back |
| E1 | A CLI test per body type (E1.11) | No separate CLI test | The CLI uses the same `Request::from` and transport path the wire tests cover |
| E2 | cURL import reads `-L` (E2.4) | Imported commands always follow redirects | Pasted commands keep behaving as they did; turning the switch off on import would surprise users |
| E2 | Not planned | Code generators ignore the switch | Each target library keeps its own redirect default |
| E3 | "Final reqwest request" headers (E3.1) | `Host` and `Content-Length` are not listed | hyper adds them below reqwest, after the snapshot is taken |
| E6 | `disabled: BTreeSet<String>` (E6.1) | `disabled: HashMap<String, String>` beside `variables` | `variables` keeps meaning "what resolves", so every resolution path, `pm.environment` and the undefined warnings skip a disabled variable with no change of their own |
| E6 | Secret values follow the "Include secrets" switch (E6.5) | Environment menu has **Export…** (secret values blanked, placeholders kept) and **Export with secrets…** | Environment export has no dialog to host the switch |
| E6 | Not planned | Postman environment import no longer warns about disabled or secret variables | Both are now kept |
| E7 | Copy sits next to the original (implied by E7.1) | A folder copy is the last folder of its parent; a collection copy is the last collection | Same ordering rule as a new folder or collection |
| E7 | Not planned | Save as starts from the tab's current folder or collection, and keeps the name | The Save dialog otherwise guesses nothing; for a copy, the current place is the likely target |
| E8 | Esc restores the previous expand state (E8.3) | Filtering never writes `expanded`; matching folders render open from the filter alone | Nothing to restore, so nothing can be lost |
| E9 | `reqwest_cookie_store` crate (E9.1, G3) | Own 150-line `CookieJar` over `cookie_store` | `cookie_store` was already in the tree through reqwest; no new crate to review, version pinned to reqwest's by the lockfile |
| E9 | Cookies dialog opened from the response Cookies tab and the palette (E9.2) | Also from Settings, Network, where **Manage cookies…** replaces **Clear cookies** | The old button's place is where users look for it |
| E9 | Not planned | Cookies now survive a client rebuild (TLS or network setting change) | The jar lives in app state, not in the client |
| E5 | Esc clears the filter (E5.2) | Esc clears through the global Escape handler while the History panel is shown | The text input has no Esc hook of its own |

## Verification

| Claim | How to check | Status |
|---|---|---|
| Form-data without files is multipart | Wire test E1.4 | passed |
| Old saved form requests send unchanged | `pre_e1_form_requests_keep_the_encoding_they_were_sent_with`, `a_legacy_text_only_form_is_still_sent_urlencoded` | passed |
| New body types round-trip through Postman, cURL, codegen | Format tests E1.7-E1.9 | passed |
| Redirect switch works | Wire test E2.5 | passed |
| Request tab shows what went on the wire, masked | Test E3.5 | passed |
| Batch tab close never loses a draft silently | Reducer tests E4.5 | passed |
| History delete and save work | Tests E5.5 | passed |
| Disabled env variables never sent | `a_switched_off_variable_never_resolves_and_keeps_its_flags_through_a_rename_and_restart`, `a_disabled_variable_resolves_as_absent_and_keeps_its_value` | passed |
| Duplicates share no ids | `a_duplicated_folder_shares_no_id_and_editing_it_leaves_the_original`, `a_duplicated_collection_is_a_new_collection_with_fresh_ids_and_its_own_git_file`, `save_as_writes_a_copy_and_the_tab_moves_to_it` | passed |
| Collections filter keeps ancestors, restores the tree, blocks drag | `the_filter_shows_matching_requests_under_open_ancestors_and_esc_restores_the_tree`, `rows_cannot_be_dragged_while_filtering` | passed |
| Cookie edits apply | `cookies_in_a_shared_jar_follow_its_edits_on_the_next_request` (wire), `crates/rustman-http/src/cookies.rs` tests, `cookies_are_added_edited_and_deleted_through_the_dialog`, `the_jar_survives_a_new_client` | passed |

Known environment failures (fail on `dev` before and after Track E1, unrelated to this plan):
- `rustman-git` `the_identity_is_the_one_git_itself_would_commit_with` (depends on the local git identity configuration).
- `rustman-http` `loopback_skips_the_environment_s_proxy_and_other_hosts_use_it` (depends on the local proxy environment).

Every phase: `cargo test --workspace --all-targets`, `cargo test --no-default-features -p rustman -p rustman-cli`, `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` for touched crates.

Manual smoke checklist (`cargo run`). Not yet run for Tracks E1 and E2; tick each item when checked by hand.
- [ ] Send each body type to a local echo server; check Content-Type and body.
- [ ] Import a real Postman collection with urlencoded, formdata, file and XML requests; export and diff.
- [ ] Turn redirects off on a 302 endpoint.
- [ ] Open the Request tab after Bearer and Digest sends; reveal and hide.
- [ ] Close others / to the right / all with one unsaved tab.
- [ ] Filter, delete and save from History; restart and check.
- [ ] Disable and mark secret an environment variable; send; export to Postman.
- [ ] Duplicate a collection, edit the copy, check the original.
- [ ] Filter the sidebar; drag is disabled while filtering.
- [ ] Edit and delete a cookie; send again.

## Critical files

- `crates/rustman-core/src/domain/request.rs`, `collection.rs`, `environment.rs`, `history.rs`
- `crates/rustman-http/src/request.rs`, `redirect.rs`, `client.rs`, `transport.rs`, `tests/wire.rs`
- `crates/rustman-formats/src/import/postman.rs`, Postman export, `curl/`, `codegen/`, OpenAPI import
- `crates/rustman-store/src/schema.rs`, `environments.rs`, `history.rs`, `requests.rs`
- `src/message.rs`, `src/app/update/*`, `src/app/request_ops.rs`
- `src/ui/request/body.rs`, `settings.rs`, `tabs.rs`; `src/ui/response/tabs.rs`, `mod.rs`, `sent.rs` (E3); `src/ui/layout/tab_bar.rs` (E4); `src/ui/sidebar/history/mod.rs`, `model.rs` (E5), `environments/mod.rs`, `collections/menu.rs`, `collections/model.rs`
- `src/app/update/sidebar/history.rs` (E5), `crates/rustman-core/src/domain/response.rs` (`SentRequest`, E3)
- `tests/fixtures/golden/`, `tests/fixtures/golden/legacy/saved_request_variants_2026_12_e1.json`, `src/golden_tests.rs`
- `docs/DEVELOPMENT.md`, `CHANGELOG.md`
