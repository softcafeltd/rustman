# Generate Code: syntax colour per language

Living document. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`.
Last updated: 2026-12-05. Progress: 0 / 1 phases done (G1 in review: manual smoke pending).
Rule: a phase is `DONE` only when every exit-criteria box in it is ticked.


## Dashboard

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| G1 | Highlighted read-only code viewer in the Generate Code dialog | IN REVIEW | no | none |

## Context

The Generate Code dialog renders the generated snippet as one plain `text(...)` in a single colour,
whatever language is picked (`src/ui/layout/dialogs/mod.rs:381`). The app already has everything
needed for colour:

- `Lang::syntax()` already maps every language to a syntect extension (`sh`, `js`, `py`, `go`,
  `rs`, `java`, `cs`, `php`) at `crates/rustman-formats/src/codegen/mod.rs:61`. It is unused.
- `make_code_editor(content, syntax)` builds a themed syntect-highlighted `CodeEditor`
  (`src/state/tabs.rs:1352`). The vendored editor resolves syntax via `find_syntax_by_extension`
  on syntect's default set (`vendor/iced-code-editor/src/canvas_editor/canvas_impl.rs:2653`),
  which covers all eight extensions. PHP output starts with `<?php` (`codegen/php.rs:18`), so
  the PHP grammar engages.
- A read-only editor pattern exists: `ResponseMsg::FilterEdited` drops content edits via
  `editor_message_edits_content` and forwards the rest (`src/app/update/response.rs:277`).
- Generated text is set in `open_code_dialog` / `refresh_code` (`src/app/update/request.rs:36-51`),
  the only two writers of `curl_modal_command`.
- Theme switch re-styles editors through `sync_editor_themes` (`src/state/tabs.rs:873`,
  called from `src/app/update/settings.rs:14`).

## Decisions

| # | Decision | Rationale | Status |
|---|---|---|---|
| D1 | Reuse vendored `CodeEditor` read-only, not a new syntect `rich_text` renderer | Same colours/theme as body and response editors, selection + scroll free, no new dependency | AGREED |
| D2 | Keep `head_capped` preview cap; Copy still takes full `curl_modal_command` | Huge exports stay cheap to load in the editor buffer | AGREED |

## G1: Highlighted read-only code viewer
Status: IN REVIEW · Blocks: none · Depends on: none · Est: 0.5 day

- [x] G1.1 Load `frontend-design` skill before the UI change (global rule).
- [x] G1.2 `AppState`: add `curl_modal_editor: CodeEditor` beside `curl_modal_command`
      (`src/app/mod.rs:135`), init `make_code_editor("", "txt")` in `src/app/boot.rs:172`.
- [x] G1.3 `request.rs`: one helper `set_code(state, code)` used by `open_code_dialog` and
      `refresh_code`; stores the full string and rebuilds the editor with
      `make_code_editor(head_capped(&code, EXPORT_PREVIEW_BYTES), state.chrome.code_lang.syntax())`.
- [x] G1.4 `message.rs`: add `RequestMsg::CodeViewerEdited(iced_code_editor::Message)`; handle like
      `FilterEdited` (drop `editor_message_edits_content` and `VimKey`, forward the rest to
      `curl_modal_editor.update`). Make `editor_message_edits_content` reachable from `request.rs`
      if it is private.
- [x] G1.5 `CloseCurlModal`: call `curl_modal_editor.lose_focus()` so global shortcuts work again.
- [x] G1.6 Dialog view (`dialogs/mod.rs:381`): replace the `scroll::both(text(head))` block with
      `state.curl_modal_editor.view().map(CodeViewerEdited)` in a container of `COMMAND_HEIGHT`,
      inside the existing `panel(...)`. Keep the size warning line.
- [x] G1.7 Theme switch: re-style `curl_modal_editor` next to the `sync_editor_themes` loop in
      `src/app/update/settings.rs:14`.
- [x] G1.8 Tests in `src/app/update/sidebar/environments.rs` next to the existing language test
      (`:321`): after `CodeLangChanged(PythonRequests)` the editor syntax is `py` and content
      equals the command; an edit message (`CharacterInput`) leaves content unchanged.
- [x] G1.9 `CHANGELOG.md` entry.

Exit criteria
- [ ] Every language in `Lang::ALL` shows coloured tokens in both light and dark themes.
- [ ] Switching language or the Keep `{{variables}}` toggle recolours immediately.
- [ ] Viewer text can be selected and scrolled but not edited.
- [ ] Copy still copies the full command, including above the preview cap.
- [ ] `cargo test --workspace --all-targets` and `cargo test --no-default-features -p rustman -p rustman-cli` pass.

## Verification

| Claim | Status |
|---|---|
| Editor syntax follows `Lang::syntax()` (unit test G1.8) | DONE |
| Edit messages ignored (unit test G1.8) | DONE |

Manual smoke (`cargo run`):
- [ ] Open Generate Code, cycle all 9 languages, confirm colours.
- [ ] Toggle theme with dialog content generated; reopen; colours match theme.
- [ ] Type into viewer: nothing changes. Ctrl+C on selection works. Escape / Close dismisses.
- [ ] After closing, Ctrl+Enter send shortcut still works (focus released).

## Critical files
- `src/ui/layout/dialogs/mod.rs`
- `src/app/update/request.rs`
- `src/app/mod.rs`, `src/app/boot.rs`
- `src/message.rs`
- `src/app/update/settings.rs`
- `src/state/tabs.rs` (reuse `make_code_editor`)
- `crates/rustman-formats/src/codegen/mod.rs` (reuse `Lang::syntax`)
