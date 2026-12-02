# SoftCafe documentation and open-source rebrand

*Living document: update it as work lands. Status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`. A phase cannot be marked `DONE` until every exit-criteria box in it is ticked. Task IDs are stable once published, so commits and PRs can cite them (`D3.1`). To resume, read the dashboard and take the next unblocked phase.*

Last updated: 2026-12-02 · **0 / 6 phases done** (D1-D5 IN REVIEW, D6 IN PROGRESS)

## Progress dashboard

| Phase | Name | Status | Blocks | Depends on |
|-------|------|--------|--------|------------|
| D1 | Legal and attribution | IN REVIEW | D2-D5 | none |
| D2 | Packaging identifiers | IN REVIEW | none | D1 |
| D3 | Community and governance files | IN REVIEW | D4 | D1 |
| D4 | Core documentation rewrite | IN REVIEW | D5 | D1, D3 |
| D5 | HTML site | IN REVIEW | none | D4 |
| D6 | Verification | IN PROGRESS | release | D1-D5 |

### Gates

| Gate | Condition | Met |
|------|-----------|-----|
| G1 | Upstream copyright kept in `LICENSE` next to SoftCafe's | Yes |
| G2 | No upstream host, Discord link or upstream author link outside credit lines | Yes |
| G3 | `tests/offline_guard.rs` passes | Not yet run (exe locked) |
| G4 | Maintainers confirm the `@softcafeltd/maintainers` team exists | No |

## Context

Rustman is a fork of `rust-man-org/rustman` (MIT, copyright 2026 Animesh Chaudhri, fork point `d47e1df`). SoftCafe IT Solution Ltd (softcafesolution.com) maintains it as an open source alternative to Postman. Before this work the docs were first person, linked to upstream (readme.md, docs/index.html, docs/scripting.html), `Cargo.toml` and `build.rs` named the upstream author, and the repository had no community files.

## Decisions log

| # | Decision | Rationale | Status |
|---|----------|-----------|--------|
| 1 | Keep MIT, two copyright lines (upstream, SoftCafe) | MIT requires the notice to stay; upstream code cannot be relicensed | AGREED |
| 2 | Keep the name "Rustman" | Smallest change; credit upstream in NOTICE | AGREED |
| 3 | GitHub-only links: releases, issues, Discussions | No Discord or custom site yet | AGREED |
| 4 | Security and conduct reports through GitHub private advisories, no email | No project mailbox | AGREED |
| 5 | Identifiers: `com.softcafesolution.rustman` | Reverse DNS of softcafesolution.com | AGREED |
| 6 | DCO sign-off, no CLA | Low friction, inbound equals outbound | AGREED |
| 7 | Team voice "we"; plan docs keep their history | Plan task IDs are cited from commits | AGREED |
| 8 | Remove the site's live fetch of the version from upstream | It was an outside network request from a page of an offline-first project | AGREED |

# Phase D1: Legal and attribution
Status: IN REVIEW · Blocks: D2-D5 · Depends on: none · Est: 0.5 day

- [x] D1.1 `LICENSE` has both copyright lines
- [x] D1.2 `NOTICE.md` records the fork point, upstream author and bundled material
- [x] D1.3 `Cargo.toml` authors, repository and homepage
- [x] D1.4 `build.rs` company name and copyright strings

### Exit criteria
- [x] `LICENSE` keeps the upstream line
- [x] `cargo metadata` shows the new authors
- [x] `cargo deny check` passes

# Phase D2: Packaging identifiers
Status: IN REVIEW · Blocks: none · Depends on: D1 · Est: 0.5 day

- [x] D2.1 Desktop file renamed to `com.softcafesolution.rustman.desktop`
- [x] D2.2 `install-desktop-entry.sh`, `release.yml` (copy path, bundle id, release notes no longer claim auto-update)
- [x] D2.3 `APP_ID` in `src/app/mod.rs` matches `StartupWMClass`

### Exit criteria
- [x] No `animeshchaudhri` left outside `LICENSE`, `NOTICE.md` and git history
- [x] `cargo check --workspace --all-targets` passes

# Phase D3: Community and governance files
Status: IN REVIEW · Blocks: D4 · Depends on: D1 · Est: 1 day

- [x] D3.1 `CONTRIBUTING.md`
- [x] D3.2 `CODE_OF_CONDUCT.md` (Contributor Covenant 2.1)
- [x] D3.3 `SECURITY.md`
- [x] D3.4 `GOVERNANCE.md`
- [x] D3.5 `ROADMAP.md`
- [x] D3.6 `CHANGELOG.md`
- [x] D3.7 `.github` issue forms, pull request template, `CODEOWNERS`

### Exit criteria
- [x] No invented email addresses
- [x] Internal links resolve
- [ ] `@softcafeltd/maintainers` team exists (G4)

# Phase D4: Core documentation rewrite
Status: IN REVIEW · Blocks: D5 · Depends on: D1, D3 · Est: 1 day

- [x] D4.1 `readme.md`
- [x] D4.2 `docs/DEVELOPMENT.md` (voice, stale line counts, variable scopes row, roadmap link)
- [x] D4.3 `docs/SECURITY_AUDIT.md` header
- [x] D4.4 `docs/plan/*.md` checked: no upstream links, left unchanged
- [x] D4.5 `CLAUDE.md` pointers

### Exit criteria
- [x] No first-person voice left in the rewritten documents
- [x] Grep for upstream names returns credit lines only

# Phase D5: HTML site
Status: IN REVIEW · Blocks: none · Depends on: D4 · Est: 0.5 day

- [x] D5.1 `docs/index.html` links, hero, footer, roadmap blurb, runner status
- [x] D5.2 Live version fetch removed
- [x] D5.3 `docs/scripting.html` links and footer

### Exit criteria
- [x] No Discord link or runtime outside request in either page
- [ ] Both pages open without console errors

# Phase D6: Verification
Status: IN PROGRESS · Blocks: release · Depends on: D1-D5 · Est: 0.5 day

- [x] D6.1 Upstream-name grep sweep
- [ ] D6.2 `cargo check --workspace` and `cargo deny check` pass; `cargo test --test offline_guard` still to run (blocked while `rustman.exe` is running)
- [ ] D6.3 Relative Markdown links pass; browser check of the site still to do
- [ ] D6.4 Dashboard updated

### Exit criteria
- [ ] All of the above pass

## Verification

| Claim | Status |
|-------|--------|
| Upstream references limited to credit lines | DONE |
| Build and deny pass; offline guard not run | IN PROGRESS |
| Markdown links resolve | DONE |

Manual smoke: open `docs/index.html` and `docs/scripting.html` locally; read each new Markdown file rendered on GitHub; confirm Discussions and private vulnerability reporting are enabled in the repository settings.

## Critical files
`LICENSE`, `NOTICE.md`, `readme.md`, `CONTRIBUTING.md`, `SECURITY.md`, `GOVERNANCE.md`, `ROADMAP.md`, `CHANGELOG.md`, `Cargo.toml`, `build.rs`, `src/app/mod.rs`, `packaging/linux/`, `.github/`, `docs/index.html`, `docs/scripting.html`, `docs/DEVELOPMENT.md`.
