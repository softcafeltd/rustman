# Variables everywhere: colour, hover, edit and inline-create in every field

*Living document. First implementation step: copy to `docs/plan/variable-everywhere.md`. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published.*

Last updated: 2026-12-02 · **0 / 4 phases done** (X1-X4 IN REVIEW: waiting on the user's check in the running app)

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|-------|------|--------|--------|------------|
| X1 | Colour `{{vars}}` in every single-line field | IN REVIEW | X3 | V1 (done) |
| X2 | Hover/edit/create in remaining single-line fields (keys, form-data, urlencoded) | IN REVIEW | none | X1 |
| X3 | Secret: masked fields hoverable + secret flag on inline create | IN REVIEW | none | X1 |
| X4 | Body editor (JSON/Text/GraphQL query+variables): colour, hover, edit, create (patch vendor) | IN REVIEW | none | X1 (shared colour logic) |

## Context
User request: Postman-style variable handling in URL, headers, secret fields, auth, request body. Undefined variables can be created inline (as URL does today).

Findings (V1, commit 37aa341):
- Hover card + inline create already work in URL, param values, header values, auth fields (`src/ui/request/var_card.rs:23` `Vars::wrap`, `src/ui/widgets/var_hover.rs`). User confirms: works in header and auth.
- Defined/undefined colouring exists only in the URL bar, via `text_editor` highlighter (`var_hover.rs:443` `VariableHighlighter`, `url_bar.rs:107`). `text_input` fields (`cell.rs:37`, `kv_table.rs:211`, `auth.rs:400`) have no highlighter, so no colour.
- Body editor is the canvas `iced-code-editor` (`src/ui/request/body.rs:29,40,44`; `vendor/iced-code-editor/src/canvas_editor/`). No `{{var}}` awareness: no colour, hover, or resolve hook. It has a monospace grid, `calculate_cursor_from_point` (`cursor.rs:411`), `text_start_x`, `gutter_width`, `viewport_scroll`, `horizontal_scroll_offset`, wrapping via `visual_lines_cached`.
- Masked fields are skipped on purpose: `kv_table.rs:112` (`!r.masked`), `auth.rs:408` (`value: ""` when secure). Variable already has a secret flag (`src/ui/layout/dialogs/variables.rs:65` `masked: secret`).
- Key cells (`kv_table.rs:105`) and form-data rows (`body.rs:265,278`) have no wrapper.
- Body send path already resolves `{{vars}}` text at send (`request_ops.rs`); need to confirm body, form-data and urlencoded all go through `substitute` (X4.1).

## Decisions log

| # | Decision | Rationale | Status |
|---|----------|-----------|--------|
| D44 | `var_hover` recolours the text of a `text_input` field: when a field has a variable and the text fits, the input's own text goes transparent and the wrapper draws the text with each `{{name}}` in the URL bar's pair (accent text defined, warning undefined; dynamic counts as defined) | Painting under the glyphs is impossible (input background opaque); re-drawing glyphs double-renders AA. Tint with alpha plus underline is robust and keeps text legible | AGREED (proposed, user may change) |
| D45 | Colour needs the `defined` name list in every field: one `VariableColors` built once per view in `ui/layout/mod.rs:370 vars()`, carried by `Vars` | One source for URL, cells, auth, body | AGREED |
| D46 | Colour and hover off while the `text_input` text is wider than the box (same as D42) | Scroll offset private to iced; wrong paint worse than none | AGREED |
| D47 | Body editor: patch vendor with a small API: `variable_ranges` decorations (line, col range, colour) painted in the content layer, `point_to_position(Point) -> Option<(line,col)>`, `position_to_rect(line,col) -> Rectangle`. Fork stays free of Rustman types | Keeps vendor generic; app owns `{{}}` parsing via `template::variable_spans` | AGREED |
| D48 | Body hover uses same card, new `VarField::Body(BodyPane)`; card anchored to span rect from `position_to_rect` | Reuse V1 reducer unchanged | AGREED |
| D49 | Masked fields: hit-test and colour use the real text laid out in the monospace/UI font with bullet widths (iced secure input draws `•` per char), card shows the value masked with a reveal toggle | Hover must not leak a secret by default | AGREED |
| D50 | Inline create gets a `Secret` toggle (draft masked when on); lookup of a secret variable opens the card masked with reveal. Needs variable `secret` flag on environment, collection, globals targets (check each domain type in X3.1) | User chose "Both" | AGREED |
| D51 | Form-data text values, urlencoded values and key cells (param/header names) get the same wrapper. File rows excluded | User choice | AGREED |
| D53 | Environments keep no secret flag (a plain name-to-value map), so the Secret toggle is offered for Collection and Globals targets only; the toggle is off and inert when Environment is the target | Adding a flag to environments would change the stored shape and goldens for no request of the user | AGREED |
| D54 | The body editor recolours the `{{name}}` text itself (vendor decorator splits tokens, repainted when the defined set changes); hover is a `Locator` on the shared `var_hover` widget | Canvas draws text above geometry, so no overlay trick needed | AGREED |
| D55 | There is no urlencoded body type in Rustman, only Form (multipart); X2 covers Form | Nothing to wire | AGREED |
| D52 | Scripts, WebSocket, settings: out of scope | Not Postman parity | AGREED |

---

# Phase X1: Colour `{{vars}}` in every single-line field
Status: IN REVIEW · Blocks: X3 · Depends on: V1 · Est: 1-2 days

- [x] X1.1 Widget: `var_hover` paints defined/undefined tint + underline for each span after `content.draw`; reuse the shaped `Paragraph` and `span_bounds`; skip when scrolled (D46)
- [x] X1.2 `Vars` carries `VariableColors { defined, known, unknown }` built once in `ui/layout/mod.rs:370 vars()` from the effective env; URL bar keeps its highlighter and reads the same value
- [x] X1.3 Colour tokens: `t.status.success`/`t.status.error` (or accent/warning) with alpha for the tint; contrast checked in light and dark themes
- [x] X1.4 Tests: pure function `span_marks(text, colors) -> Vec<(Range, Known)>`; widget test that a field with one defined and one undefined span yields two marks; no marks for plain text
- [x] X1.5 Redraw: card save, env switch and typing refresh marks the same frame (state-derived, no cache beyond `shape`)

### Exit criteria
- [ ] Headers, params, auth fields show defined and undefined variables in different colours
- [ ] Switching the active environment recolours without restart
- [ ] `cargo test --workspace --all-targets`, `--no-default-features` pass; clippy clean on touched crates

---

# Phase X2: Remaining single-line fields
Status: IN REVIEW · Blocks: none · Depends on: X1 · Est: 1 day

- [x] X2.1 `VarField::Key` variants: `param_key:<id>`, `header_key:<id>`; wrap key cell in `kv_table.rs:105` via a `wrap_key` twin of `wrap_value`
- [x] X2.2 Form-data text value and key in `body.rs:265,278`; urlencoded rows (check `BodyType` list for the urlencoded editor, wire the same way)
- [x] X2.3 `text_cell` (`cell.rs:37`) takes an optional `Vars` + field id so `body.rs` stays one call
- [x] X2.4 Reducer: no change expected (field string is opaque); add tests for key/form fields opening the card
- [x] X2.5 Description column cells excluded (not sent)

### Exit criteria
- [ ] Hover, colour, edit and create work in param keys, header keys, form-data keys and text values, urlencoded
- [ ] Tests green as X1

---

# Phase X3: Secret
Status: IN REVIEW · Blocks: none · Depends on: X1 · Est: 1-2 days

- [x] X3.1 Audit secret flag per scope: environment variables (`environment.rs`), collection `Variable.secret`, globals; add where missing via a numbered rusqlite migration (D6 style) only if a scope lacks it; golden fixtures per `src/golden_tests.rs` rules
- [x] X3.2 `lookup` returns `secret: bool`; `VarCard` gets `secret`, `revealed`
- [x] X3.3 Card view: masked draft via `text_input.secure(!revealed)`, eye toggle; `Secret` checkbox in the "Add to" row for undefined; `VarCardMsg::{SecretToggled, RevealToggled}`
- [x] X3.4 Widget: allow masked fields (`auth.rs:408`, `kv_table.rs:112`): hit-test against `"•" * n` text widths (D49), colour the same; card never auto-reveals
- [x] X3.5 Reducer: Saved writes the secret flag on create; edit keeps the flag; git store keeps stripping secrets (existing `keep_local_secrets`)
- [x] X3.6 Tests: secret create per target, masked card does not expose value in draft view until reveal, secret not written to git store

### Exit criteria
- [ ] Hovering `{{token}}` inside a masked password field opens a masked card
- [ ] A variable created with Secret is masked in the Environments panel and stripped from the git JSON
- [ ] Tests green

---

# Phase X4: Request body editor
Status: IN REVIEW · Blocks: none · Depends on: X1 · Est: 4-5 days

- [x] X4.1 Verify send path: body JSON/Text, GraphQL query, GraphQL variables, form-data, urlencoded all run `substitute` (`request_ops.rs`, `rustman_core::resolve`); add a failing test first if one is missed (JSON string escaping of the substituted value: decide raw insert, as Postman)
- [x] X4.2 Vendor API (`vendor/iced-code-editor`): `set_decorations(Vec<Decoration { line, col_start, col_end, color }>)` painted in the content layer (tint plus underline, like X1); `point_to_position(Point) -> Option<(usize, usize)>` reusing `calculate_cursor_from_point` without the gutter-clamp side effects; `position_to_rect(line, col, len) -> Rectangle`; honour `viewport_scroll`, `horizontal_scroll_offset`, wrapping
- [x] X4.3 Vendor tests under `vendor/iced-code-editor/tests/`: hit test on wrapped and scrolled lines, CJK widths, decoration survives edit
- [x] X4.4 App: decorations recomputed when text, env, or defined set changes (`template::variable_spans` per line; cheap, cap for very large bodies, same cap as `INLINE_LIMIT` spirit; skip above e.g. 1 MB)
- [x] X4.5 Hover wrapper variant `body_hover(editor_element, hit: impl Fn(Point)->Option<(name, Rectangle)>)`: same dwell/grace/overlay code, factored from `var_hover.rs` (extract the shared `CardOverlay` + dwell machine; no second copy)
- [x] X4.6 `VarField::Body(BodyPane::{Main, GraphqlQuery, GraphqlVariables})`; card shows in all three; reducer unchanged
- [ ] X4.7 (DEFERRED: not asked in the user's request; needs a vendor completion hook) Editor completion: typing `{{` opens the same suggestion list used in the URL bar (`template::completions`) if vendor completion hook allows; otherwise defer and log in decisions
- [x] X4.8 Docs: readme feature line, `docs/DEVELOPMENT.md` widget and vendor note, this plan

### Exit criteria
- [ ] `{{var}}` in JSON, Text, GraphQL query and variables is coloured defined vs undefined
- [ ] Hovering opens the card; edit saves to its scope; undefined can be created inline (env/collection/globals, optional Secret)
- [ ] Sent body contains the substituted value (test)
- [ ] Vendor fork builds with no git deps; `cargo deny check` clean; all tests green

---

## Verification
- Unit: span marks, hit-test, reducer per scope and field kind, secret flag, vendor hit-test and decorations, send-path substitution for each body type.
- Gates: `cargo test --workspace --all-targets`; `cargo test --no-default-features -p rustman -p rustman-cli`; `cargo clippy -p <crate> --all-targets -- -D warnings` for touched crates; `tests/offline_guard.rs`; goldens untouched unless X3 adds a field (then bless per CLAUDE.md rules).
- Manual smoke (user): define `{{base}}` in env; header `X-A: {{base}}{{nope}}` shows two colours; hover `{{nope}}` > Add to Globals with Secret > colour flips; Basic password `{{pw}}` hover shows masked card; JSON body `{"a":"{{base}}","b":"{{nope}}"}` coloured, hover and add; send and check outgoing body in Console/History.

## Critical files
- widget: `src/ui/widgets/var_hover.rs` (paint, masked, shared overlay), `src/ui/request/var_card.rs` (`Vars`, card view)
- state/app: `src/state/var_card.rs`, `src/app/update/var_card.rs`, `src/message.rs` (`VarCardMsg`), `src/ui/layout/mod.rs:370`
- ui: `src/ui/components/kv_table.rs`, `src/ui/request/{cell,headers,params,auth,body}.rs`
- core: `crates/rustman-core/src/domain/environment.rs` (`lookup`, secret), `template.rs`
- vendor: `vendor/iced-code-editor/src/canvas_editor/{mod,cursor,canvas_impl}.rs`
- docs: `docs/plan/variable-everywhere.md`, `readme.md`, `docs/DEVELOPMENT.md`
