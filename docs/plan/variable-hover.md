# Variable hover: see and edit a `{{variable}}` where it is used

*Living document. First implementation step: copy this file to `docs/plan/variable-hover.md` and keep it updated. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published.*

Last updated: 2026-12-02 · **0 / 1 phases done** (V1 in review: waiting on the user's check in the running app)

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|-------|------|--------|--------|------------|
| V1 | Variable hover card with inline edit | IN REVIEW | none | W1 (usability-round, done) |

## Context
User request: hovering a `{{variable}}` should show its value and allow editing it in place, like Postman. Today the only signals are the expanded-URL preview line and the unresolved warning (`src/ui/request/url_bar.rs:317,403`); changing a value means opening the Environments/Variables dialog.

Findings:
- URL field is an iced `text_editor`, MONO font, `Wrapping::None`, no horizontal scroll (`src/ui/request/url_bar.rs:74`; iced_widget 0.14.2 `text_editor.rs` scrolls only vertically). Mouse x maps directly to a character.
- Param/header value cells are `text_input` via `text_cell` (`src/ui/request/cell.rs:37`); auth fields are `text_input` (`src/ui/request/auth.rs:395`). `text_input` scrolls horizontally only when its text is wider than the box.
- `ui::components::menu::popover` (`src/ui/components/menu.rs:214`) already floats a panel in an overlay with placement (`place`), outside-click and Esc dismiss. Reuse its placement and dismiss logic.
- Scope lookup pieces exist: `layered_with_globals` (`crates/rustman-core/src/domain/environment.rs:30`), `AppState::effective_env_for` (`src/app/mod.rs:244`), `template::unresolved_names`/`completions`, `dynamic::is_dynamic`.
- Saving per scope exists: `Change::PutEnvironment`, `Change::PutCollection`, `Change::PutGlobals` (`src/app/scripting.rs:18-51`); `variable::apply_script_changes` sets a collection/global value.
- iced `Paragraph::hit_test` (iced_core 0.14 `text/paragraph.rs:58`) maps a point to a character index for any text, font and size.

## Decisions log

| # | Decision | Rationale | Status |
|---|----------|-----------|--------|
| D36 | A custom wrapper widget `var_hover` (in `src/ui/widgets/`) sits around a field, hit-tests the cursor against its text with an iced `Paragraph`, and floats the card as its own overlay anchored to the `{{name}}` span | iced fields expose no per-span hover; a wrapper keeps the fields unchanged | AGREED |
| D37 | Card opens after the cursor rests ~350 ms on a variable; it stays while the cursor is on the span or the card, or while its value field is focused; it closes 300 ms after the cursor leaves both, on Esc, or on a click outside | Postman-like; grace lets the mouse travel from span to card | AGREED |
| D38 | Card content: name, value, where it comes from ("Environment: Local", "Collection", "Globals", "Generated at send", "Not defined"). Editable value field; Enter or Save writes it to the scope it comes from. An undefined name gets an "Add to" choice: active environment (default), collection (only for a saved request), globals | Edit lands where the value lives; no surprise new scope | AGREED |
| D39 | Collection and global edits set the current value (`effective_value`), never the shared initial value | Matches how script changes are kept local (`save_collection_changes`) | AGREED |
| D40 | `{{$dynamic}}` names are read-only in the card ("Generated at send", plus an example) | Nothing to edit | AGREED |
| D41 | Covered fields: URL bar, param values, header values, auth fields. Body editor (vendored `iced-code-editor`) is out of this phase | Body editor needs changes in the vendored fork; separate phase if wanted | AGREED |
| D42 | In a `text_input` whose text is wider than the box (scrolled), hover is off for that field | Scroll offset is private to iced; a wrong hit is worse than no card | AGREED |
| D43 | URL bar colours `{{name}}` through a `text_editor` highlighter: accent when defined, error colour when not | Shows what is hoverable; cheap with `highlight_with` | AGREED |

---

# Phase V1: Variable hover card with inline edit
Status: IN REVIEW · Blocks: none · Depends on: W1 · Est: 3-4 days

- [x] V1.1 Core: `template::variable_spans(text) -> Vec<(Range<usize>, String)>` (byte ranges of each `{{name}}`, trimmed name); unit tests for whitespace, unclosed braces, adjacent and repeated names, non-ASCII text
- [x] V1.2 Core: `environment::lookup(globals, collection_vars, env, name) -> Lookup { value: Option<String>, scope: Scope }` with `Scope { Environment(name), Collection, Globals, Dynamic, Undefined }`, same precedence as `layered_with_globals`; tests per precedence pair
- [x] V1.3 Widget `src/ui/widgets/var_hover.rs`: wraps a field element; inputs: text, font, size, left padding, `on_open(name, field)`, optional card element. Builds and caches a `Paragraph` for the text, hit-tests on cursor move, tracks dwell and grace with `shell.request_redraw_at`, draws the card as an overlay placed with `menu::place`, Esc and outside click close. Skips hit tests when the text is wider than the field (D42)
- [x] V1.4 State: `AppState.var_card: Option<VarCard { tab_id, field: VarField, name, draft, target: Scope }>`, `VarField { Url, Param(usize), Header(usize), Auth(AuthField) }`; message family `VarCardMsg { Opened, Closed, DraftChanged, TargetChosen, Saved }`
- [x] V1.5 Reducer `src/app/update/var_card.rs`: Opened fills the draft from `lookup`; Saved writes to the scope (environment variables map, collection variable current value, globals via `apply_script_changes`-style set), persists with `Change::Put*`, closes; Saved on an undefined name adds it to the chosen target; dynamic names never save
- [x] V1.6 Card view `src/ui/request/var_card.rs`: name in MONO, scope line, value `text_input` (Enter saves), "Add to" pick list for undefined, Save and Open-in-Environments buttons; follows existing menu panel style (`menu::panel_style`)
- [x] V1.7 Wire the widget into URL bar, param value cells, header value cells and auth fields; existing preview line, unresolved warning and completion strip refresh from the same state after a save
- [x] V1.8 URL bar highlighter for `{{name}}` (D43), defined vs undefined colour, reusing `template::variable_spans`
- [x] V1.9 Tests: reducer tests for edit in each scope, add-to for undefined, dynamic is read-only, saved value reaches the next send's resolved URL and the DB; widget hit-test unit test (index to span) on a fixed font size; view builds with the card open
- [x] V1.10 Docs: `readme.md` feature line, `docs/DEVELOPMENT.md` widget note, this plan updated

Notes from implementation:
- The "Add to" choice is a row of buttons, not a pick list: a pick list inside the card would need a nested overlay.
- Secret auth fields (a hidden password) get no card; their text is not hit-tested.
- Edits in the card are taken by Enter or Save only; moving away without saving drops the draft. While the draft differs from the value, the card does not close on its own when the pointer leaves (Esc or a click outside still close it).
- `rustman_core::dynamic::resolve` and `is_dynamic` became public for the card's example value and the URL colouring.

## 1. Backend Architecture
- Pure lookup and span functions in `rustman-core`; saving through existing `Change::PutEnvironment` / `PutCollection` / `PutGlobals`.
## 2. Database Schema & Flyway Migrations
- None. Values land in existing environment, collection and globals rows (repo uses numbered rusqlite migrations, D6; none needed).
## 3. Frontend Integration Requirements
- `var_hover` widget, hover card, URL highlighter, `VarCardMsg`.

### Exit criteria
- [x] Hovering a variable in the URL, a param, a header or an auth field shows its value and source
- [x] Editing in the card and pressing Enter changes the next send and survives a restart
- [x] An undefined variable can be added from the card to environment, collection or globals
- [x] `cargo test --workspace --all-targets` (two known Windows failures aside) and `cargo test --no-default-features -p rustman -p rustman-cli` pass; clippy clean on `rustman-core`
- [ ] User confirms card opens, stays while moving onto it, and closes as expected in the running app

## Verification
- Unit and reducer tests above; `cargo clippy -p rustman-core --all-targets -- -D warnings`; rustfmt on touched files that were fmt-clean.
- Manual smoke (user): hover `{{base}}` in URL, edit value, send, check request went to new host; hover undefined `{{token}}` in a header, add to globals, send; hover `{{$guid}}` and see read-only card; restart app and see edited values kept.

## Critical files
- core: `crates/rustman-core/src/template.rs`, `crates/rustman-core/src/domain/environment.rs`
- widget: `src/ui/widgets/var_hover.rs` (new), `src/ui/components/menu.rs` (reuse `place`, `panel_style`)
- app: `src/app/mod.rs`, `src/message.rs`, `src/app/update/var_card.rs` (new), `src/app/scripting.rs` (save helpers)
- ui: `src/ui/request/url_bar.rs`, `src/ui/request/cell.rs`, `src/ui/request/params.rs`, `src/ui/request/headers.rs`, `src/ui/request/auth.rs`, `src/ui/request/var_card.rs` (new)
- docs: `docs/plan/variable-hover.md`, `readme.md`, `docs/DEVELOPMENT.md`
