# Security and data-collection audit

Living document, updated as plan phase S1 progresses (`docs/plan/offline-postman.md`). Audited against commit `abc6898`.

## Scope and method

Static review of the app, the workspace crates and the two git-sourced dependencies. Methods: source search for network, process and file APIs, review of the resolved dependency tree (`cargo tree -e normal`, 463 unique crates), and review of `Cargo.lock` sources. Advisory scanning (`cargo audit`, `cargo deny`) is still pending because it needs the RustSec advisory database, which needs internet access once.

## Findings

| # | Area | Finding | Severity | Status |
|---|------|---------|----------|--------|
| F1 | Telemetry | No analytics, telemetry, crash-reporting or tracking crates in the dependency tree. Only `tracing-core` and `tracing-attributes` appear, which are logging facades with no exporter. | None | Verified |
| F2 | Self-update | The app called `api.github.com` for releases and could download and replace its own binary. | Medium (unwanted outbound call, binary replacement) | Fixed: crate and UI deleted in `abc6898` |
| F3 | Browser links | The About page and a hidden creator card opened GitHub, author website and `mailto:` links through `open::that`. | Low | Fixed: `OpenUrl` message and links removed in `abc6898` |
| F4 | HTTP clients | `reqwest` (user requests) and `tokio-tungstenite` (WebSocket) are the only network clients. Both are driven by URLs the user enters. | Info | Verified by source search; runtime egress test pending (S1.6) |
| F5 | Git remote | Clone, fetch, pull and push run system `git`, so they contact whatever remote the user configures. They are user-initiated. | Info | Decision pending (S1.5) |
| F6 | Git dependencies | `rustman-engine` (tag `v0.1.1`) and the `iced-code-editor` fork (tag `v0.3.13`) are fetched from GitHub at build time. | Medium (supply chain, offline build) | Pending vendoring (S1.4) |
| F7 | `rustman-engine` source | No network, process or file-system APIs. Depends only on `aes-gcm`, `sha2`, `serde_json`, `base64`. | None | Verified |
| F8 | `iced-code-editor` fork | Contains an LSP client that spawns `rust-analyzer`, behind cargo feature `lsp-process`. That feature is not enabled by the app, so the code is not compiled in. | None while disabled | Verified (`cargo tree -e features`) |
| F9 | Secrets at rest | Auth secrets are stored in plaintext in the local SQLite database. They are stripped from Git commits and exports unless "Include secrets" is chosen. | Medium on a shared machine | Open (S1.7) |
| F10 | TLS | A setting accepts invalid certificates. The status bar shows a "TLS checks off" chip while it is on. | Low (explicit user choice, visible) | Accepted |
| F11 | Opening files | `open::that` on a saved response file hands it to the OS default application. Local only. | Low | Review pending (S1.2 follow-up) |

## Pending

- Run `cargo audit` and `cargo deny check advisories bans sources` once on a machine with internet, then copy the advisory database to the offline machine or record the results here (S1.3).
- Vendor the two git dependencies and build with `cargo build --offline` (S1.4).
- Decide git remote operations (S1.5).
- Add the runtime egress test (S1.6).
- Decide on encrypting secrets at rest (S1.7).
- Review redirect handling, cookie jar scope and script sandbox limits (S1.8).
