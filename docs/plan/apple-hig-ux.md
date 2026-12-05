# Apple HIG look and feel (docs/ux.md)

*Living document. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published; never renumber.*

Last updated: 2026-12-05 · **1 / 8 phases done** (U1, U3–U6 are IN REVIEW: implemented and tested, waiting on the manual smoke list)

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|---|---|---|---|---|
| U1 | Apple palettes + follow-OS appearance | IN REVIEW | U3, U4, U5 | — |
| U2 | Animation core (`Tween`, frame subscription gate) | DONE | U3, U5, U6 | — |
| U3 | Splash fade over loaded UI | IN REVIEW | — | U1, U2 |
| U4 | Pill shapes + segmented control | IN REVIEW | U5 | U1 |
| U5 | Component refactor: top bar, sidebar, panes | IN REVIEW | U6 | U1, U2, U4 |
| U6 | Micro-animations + perf hygiene, macOS titlebar | IN REVIEW | — | U2, U5 |
| U7 | Motion and gloss pass (review feedback) | IN PROGRESS | — | U1–U6 |
| U8 | Postman-style body toolbar and per-language editor colours | IN REVIEW | — | U4 |

| Gate | Condition | Met |
|---|---|---|
| G1 | `cargo test --workspace --all-targets` green, golden fixtures unchanged or blessed per CLAUDE.md procedure | met except `rustman-git` `the_identity_is_the_one_git_itself_would_commit_with`, which fails on this machine without any change under `crates/` (pre-existing, environment) |
| G2 | Idle app: no `window::frames()` / `time::every` active (`frames_are_only_wanted_while_something_moves`) | met |
| G3 | `cargo clippy -p rustman --all-targets` adds no new warnings; `--no-default-features` still builds | met |

## Context

`docs/ux.md` asks for a macOS/HIG look: layered surfaces, Apple palettes, pills, segmented controls, splash, micro-animations, zero idle CPU. Much already exists, so this plan reshapes rather than starts over.

Audit findings:
- iced `0.14` with `tokio, advanced, image, svg` (`Cargo.toml:111`). APIs: `Task`, `Subscription`, `iced::system::{theme, theme_changes}` (no extra feature), macOS `window::settings::PlatformSpecific { titlebar_transparent, fullsize_content_view }` available.
- Token theme system: `ThemeSpec` → `Tokens` (`src/ui/theme.rs:115`, `:440`), 8 themes (`:229`–`:395`), `DEFAULT_THEME = 7`, global index `Palette::set_theme_idx` (`:730`). Theme index persisted in session (`src/app/session.rs:59`, `:85`).
- Radii comment forbids pills (`src/ui/theme.rs:37`); spacing already 4 px grid (`:45`).
- Fonts bundled: `assets/fonts/JetBrainsMono-Regular.ttf`, `NotoSans-*`; `MONO`/`UI_FONT` (`src/ui/theme.rs:6`).
- Logo: `public/rustman-logo.svg` (already `include_bytes!` in `src/ui/start.rs:18`).
- Boot is synchronous: `boot::load` (`src/app/mod.rs:187`) loads SQLite before first frame.
- Existing animation: spinner `time::every(33ms)` only while a tab loads (`src/app/subscription.rs:81`); 2 px indeterminate bar `src/ui/components/progress.rs`.
- Splitters: `src/ui/widgets/panel_splitter.rs`, `sidebar_splitter.rs`; sidebar collapse state `src/state/sidebar.rs:242`.
- Underline tab bars: `src/ui/components/tab_bar.rs`, used by `src/ui/request/tabs.rs`, `src/ui/response/tabs.rs`.
- Custom title bar with macOS traffic-light gap: `src/ui/layout/title_bar.rs:28`.

## Decisions log

| # | Decision | Rationale | Status |
|---|---|---|---|
| D1 | Full ux.md restructure, but inside existing `src/ui/` layout (`src/ui/animation.rs`, `src/ui/splash.rs`, `src/ui/components/segmented.rs`), not new top-level `src/theme.rs` | Keep crate/module conventions; `src/ui/theme.rs` already is the design system | AGREED |
| D2 | Add `Apple Dark` and `Apple Light` appended to `THEMES` (indices 8, 9); keep other 8 themes | Old sessions store `theme_idx`; appending keeps them valid | AGREED |
| D3 | Splash = short cosmetic fade (~400 ms in, cross-fade out) over already-loaded UI; boot stays synchronous | No lifecycle rewrite; never delays the user more than ~0.5 s | AGREED |
| D4 | Pills per ux.md: method picker, Send, status badges, segmented control replacing underline sub-tabs | User choice; remove "nothing is pill-shaped" rule | AGREED |
| D5 | Appearance: new "Automatic" option follows OS via `iced::system::theme()` + `theme_changes()`, mapping to Apple Dark/Light; manual pick still allowed | User choice | AGREED |
| D6 | New session field `appearance_auto: bool` with `#[serde(default, skip_serializing_if = Not::not)]`; fresh installs default to automatic, and `session_full.json` stays unchanged | Backward-compatible session format | AGREED |
| D7 | Apple Dark fields use `#3A3A3C` with muted text `#AEAEB2` (ux.md's `#98989D` is 3.95:1 there); Apple Light muted is `#636366` and its method/status colors are Apple's accessible variants, so the existing contrast tests pass unchanged | Keep the 4.5:1 / 3:1 bars the theme tests enforce | AGREED |
| D9 | Sessions follow the system unless a theme was picked after this change (`theme_manual`), so existing installs get the Apple look | Review feedback: the old saved Light theme hid the whole redesign | AGREED |
| D8 | Widget-level motion (segmented pill, sidebar collapse) keeps a `Tween` in widget state and calls `Shell::request_redraw` until it lands; only the splash and loading bar use the app-level `window::frames()` subscription | No app state or messages per animation; iced redraws only while something moves | AGREED |

## U1 — Apple palettes + follow-OS appearance
Status IN REVIEW · Blocks U3, U4, U5 · Depends on — · Est 0.5 d

- [x] U1.1 Invoke `frontend-design:frontend-design` skill before any UI edit (global rule).
- [x] U1.2 Add `APPLE_DARK` / `APPLE_LIGHT` `ThemeSpec`s in `src/ui/theme.rs` with ux.md colors (bg `#1C1C1E`/`#FFFFFF`, sidebar `#2C2C2E`/`#F2F2F7`, elevated `#3A3A3C`/`#E5E5EA`, hairline `#38383A`/`#D1D1D6`, text `#F5F5F7`/`#1D1D1F`, muted `#98989D`/`#6E6E73`, accent `#0A84FF`/`#007AFF`).
- [x] U1.3 Add `APPLE_METHODS` (GET `#30D158`, POST `#0A84FF`, PUT `#FF9F0A`, DELETE `#FF453A`, PATCH `#BF5AF2`) and a light variant that clears existing contrast tests in `theme.rs` tests.
- [x] U1.4 Add `Tokens.sidebar` surface (ux.md separates sidebar from window bg); default it to `canvas` for the old 8 themes.
- [x] U1.5 `appearance_auto` in session state + session save/load (`src/app/session.rs`); `SettingsMsg::AppearanceAuto(bool)`; on boot return `iced::system::theme()` task; subscribe `theme_changes()` only while auto.
- [x] U1.6 Settings > Appearance (`src/ui/settings/appearance.rs`): "Automatic" card before theme cards.
- [x] U1.7 Session roundtrip test for `appearance_auto`; check golden session fixture, bless only if it pins the new field.

Exit criteria:
- [x] Apple themes selectable, persisted, contrast tests pass.
- [ ] Toggling OS dark/light switches theme live while Automatic is on.
- [x] Old session files load with prior theme.

## U2 — Animation core
Status DONE · Blocks U3, U5, U6 · Depends on — · Est 0.5 d

- [x] U2.1 `src/ui/animation.rs`: `Tween { from, to, start: Instant, duration, ease }` with `value(now)`, `done(now)`; `ease_out_cubic`. No spring unless U6 needs it.
- [x] U2.2 `AppState::is_animating()` (splash or a loading tab). Widget-level motion keeps its tween in widget state instead (D8).
- [x] U2.3 `subscription.rs`: push `iced::window::frames().map(AppMsg::Frame)` only when `is_animating`; fold spinner tick into frames when loading (replace 33 ms timer).
- [x] U2.4 Unit tests: easing endpoints, `done` boundary, `is_animating` false after duration.

Exit criteria:
- [x] No frame subscription when idle (G2).
- [x] Tests pass.

## U3 — Splash fade
Status IN REVIEW · Blocks — · Depends on U1, U2 · Est 0.5 d

- [x] U3.1 `src/ui/splash.rs`: centered logo (`public/rustman-logo.svg`), "Rustman", version subtitle (`env!("CARGO_PKG_VERSION")`), on `tokens.canvas`.
- [x] U3.2 Choreography: 0–250 ms scale 0.92→1.0 + fade in; 250–400 ms hold; 400–550 ms scale 1.0→1.03 + fade out revealing the loaded workspace (stacked overlay in `ui/mod.rs`).
- [x] U3.3 A click skips (keys are not intercepted, so shortcuts keep working); the splash state ends when done so frames stop.

Exit criteria:
- [x] Total splash ≤ 550 ms, input not blocked after it.
- [x] Frame subscription ends after splash.

## U4 — Pill shapes + segmented control
Status IN REVIEW · Blocks U5 · Depends on U1 · Est 1 d

- [x] U4.1 `RADIUS_PILL` in `theme.rs`; update radii comment.
- [x] U4.2 `src/ui/components/segmented.rs`: track (`surface`), elevated active pill (`raised` + shadow), animated pill offset via U2 `Tween`.
- [x] U4.3 Replace underline tab bars in `src/ui/request/tabs.rs` (Params/Headers/Body/Auth/...) and `src/ui/response/tabs.rs` (Body/Headers/Raw/...) with segmented control; keep counts/dots support from `components/tab_bar.rs`. Open-request tab strip stays a tab strip.
- [x] U4.4 Status badge pill: soft-tinted bg (green 2xx, orange 4xx, red 5xx), muted `ms` and `KB` beside it (`src/ui/response/`).
- [x] U4.5 Method badges in sidebar rows as tinted pills.

Exit criteria:
- [ ] Every request/response sub-tab reachable by keyboard and mouse as before.
- [ ] Narrow widths: segmented control scrolls or truncates, no overflow.

## U5 — Component refactor
Status IN REVIEW · Blocks U6 · Depends on U1, U2, U4 · Est 2 d

- [x] U5.1 Top bar (`src/ui/request/url_bar.rs`): pill method `pick_list` colored by method, rounded URL input with 1.5 px accent focus ring, pill Send with hover/press states.
- [x] U5.2 Sidebar: `Tokens.sidebar` surface, hover highlights, animated collapse width (`Tween`) on existing `sidebar.collapsed`.
- [x] U5.3 Split pane: `panel_splitter` kept unchanged; hairline already token-driven.
- [x] U5.4 Audit spacing/padding in touched views to `SPACE_*` constants only.
- [x] U5.5 `styles.rs` styles are token-driven, so the Apple themes reach them without code changes.

Exit criteria:
- [ ] All existing UI tests pass; manual smoke list clean on Apple Dark, Apple Light and one legacy theme.

## U6 — Micro-animations, perf, macOS titlebar
Status IN REVIEW · Blocks — · Depends on U2, U5 · Est 0.5 d

Note: U6.3 was already in place before this plan (`src/app/mod.rs:398`).

- [x] U6.1 In-flight shimmer: reuse `components/progress.rs` indeterminate bar under the URL bar, driven by frames.
- [x] U6.2 Verified: the response viewer is a persistent `response_editor` in tab state, parsed off-thread (`viewer_processing`); `view()` re-highlights nothing.
- [x] U6.3 macOS `PlatformSpecific { titlebar_transparent: true, fullsize_content_view: true }` in `src/main.rs`, keep `TRAFFIC_LIGHTS` padding.
- [x] U6.4 CHANGELOG entry; update `docs/DEVELOPMENT.md` theme section.

Exit criteria:
- [ ] G1, G2, G3 met.

## U7 — Motion and gloss pass (review feedback)
Status IN PROGRESS · Blocks — · Depends on U1–U6 · Est 1 d

Review feedback (2026-12-05): the running app still showed the old violet Light theme and "almost no animation"; the ask is a glossy, smooth app.

- [x] U7.1 Persist `theme_manual` instead of `appearance_auto`: a session without it follows the system and boots on Apple Light (Apple Dark if it was saved), avoiding a flash of the old theme (D9).
- [x] U7.2 `ui/widgets/motion.rs`: keyed entrance (scale, slide, backdrop fade, cover fade) drawn through a render transformation, redrawing only while it runs.
- [x] U7.3 Dialogs, the palette, Settings and the runner pop in (0.96 to 1, 10 px rise, 220 ms) over a scrim that fades in; menus drop in (150 ms).
- [x] U7.4 Eased hover (140 ms `Fade`): fields and table rows (`hover_box` blends rest and hover styles), collection tree rows, segmented control segments.
- [x] U7.5 Content reveal (fade from the pane colour, 8 px rise, 260 ms) on a new response, a response tab switch, a request tab switch and a sidebar panel switch.
- [x] U7.6 Gloss: primary buttons get a top-light gradient and a soft shadow that sinks on press; the segmented pill gets a top highlight.
- [x] U7.7 Splash follows ux.md timing (350 ms in, hold to 950 ms, out by 1200 ms) with an accent glow behind the logo.
- [x] U7.9 Open-request tabs: the active tab is a raised, rounded card with a top-light gradient and a soft shadow; inactive tabs fade in a hover tint.
- [ ] U7.8 Check the running release build with agent-desktop screenshots in Apple Light and Apple Dark.

Exit criteria:
- [ ] Screenshots show the Apple palette, pills and segmented controls.
- [ ] App tests pass; no new warnings.

## U8 — Postman-style body toolbar and per-language editor colours
Status IN REVIEW · Blocks — · Depends on U4 · Est 0.5 d

Feedback: the body-type menu at the end of the tab bar hid the choice; Postman shows the modes as a row of radio buttons with a language picker next to "raw", which is quicker to read and use. Only JSON keys, strings, numbers and literals took the theme's colours; XML and HTML tags, attributes, JavaScript keywords and comments fell back to an unrelated syntect theme.

- [x] U8.1 `request::tabs::body_toolbar`: radio row (none, form-data, x-www-form-urlencoded, raw, binary, GraphQL) under the request tab bar; the body-type menu is gone from the tab bar.
- [x] U8.2 Raw opens on JSON and keeps its language when re-picked; a language menu (Text, JavaScript, JSON, HTML, XML, plus "Indent with tabs" for JSON and Text) sits next to "raw"; Beautify sits at the right for JSON.
- [x] U8.3 `iced_code_editor::TokenColors` gains `tag`, `attribute`, `keyword` and `comment` (operators take the punctuation colour, tag angle brackets the tag colour); `SyntaxColors` supplies them for every theme and the contrast test covers keyword and comment.
- [x] U8.4 Tests: mode/language mapping (`raw_keeps_its_language_and_starts_as_json`), language menu entries, editor scope colours for XML and JavaScript (`test_token_colors_cover_markup_keywords_and_comments`).

Exit criteria:
- [x] Every body type stays reachable; legacy `FormData` bodies show as form-data.
- [x] Editor and app tests pass.
- [x] Screenshot of the body toolbar and an XML body in the running release build (radio ring and dot, language menu, tags and angle brackets in the tag colour).

## Verification

| Claim | How | Status |
|---|---|---|
| Idle CPU zero | Unit test on `is_animating`; Task Manager check is manual | IN REVIEW |
| Old sessions keep theme | Legacy session golden tests | DONE |
| Format stability | `cargo test` golden tests | DONE |
| No-JS build | `cargo test --no-default-features -p rustman -p rustman-cli` | DONE |

Manual smoke:
- [ ] Launch: splash ~0.5 s, then workspace with data.
- [ ] Switch OS light/dark with Automatic on.
- [ ] Send request: shimmer runs, stops on response; status pill colors for 200/404/500.
- [ ] Collapse/expand sidebar animates; drag splitters; resize to narrow.
- [ ] Segmented control: click and keyboard switching on request and response.

## Critical files
- `src/ui/theme.rs`, `src/ui/styles.rs`
- `src/ui/animation.rs`, `src/ui/splash.rs`, `src/ui/components/segmented.rs`, `src/ui/widgets/animated_width.rs` (new)
- `src/ui/components/status_dot.rs` (pill badges), `src/ui/components/hover_box.rs` (`focus_box`), `src/ui/components/tab_bar.rs`
- `src/app/subscription.rs`, `src/app/mod.rs`, `src/app/session.rs`, `src/app/boot.rs`, `src/message.rs`
- `src/ui/request/url_bar.rs`, `src/ui/request/tabs.rs`, `src/ui/response/tabs.rs`, `src/ui/response/body.rs`
- `src/ui/sidebar/**`, `src/ui/settings/appearance.rs`, `src/ui/mod.rs`, `src/main.rs`
- `tests/fixtures/golden/` (session format), `CHANGELOG.md`
