# Security and data-collection audit

Living document, maintained by SoftCafe IT Solution Ltd and contributors, and updated as plan phase S1 progresses (`docs/plan/offline-postman.md`). To report a vulnerability, follow [SECURITY.md](../SECURITY.md).

## Scope and method

Static review of the app, the workspace crates and the two vendored dependencies. Methods: source search for network, process and file APIs, review of the resolved dependency tree (`cargo tree`), review of `Cargo.lock` sources, `cargo audit` against the RustSec database, and `cargo deny check` (advisories, licenses, bans, sources, configured in `deny.toml`). A runtime network capture on an offline machine is still pending (plan task Q7.3).

## Findings

| # | Area | Finding | Severity | Status |
|---|------|---------|----------|--------|
| F1 | Telemetry | No analytics, telemetry, crash-reporting or tracking crates in the dependency tree. Only `tracing-core` and `tracing-attributes` appear, which are logging facades with no exporter. | None | Verified; guarded by `tests/offline_guard.rs` |
| F2 | Self-update | The app called `api.github.com` for releases and could download and replace its own binary. | Medium | Fixed: crate and UI deleted (`abc6898`) |
| F3 | Browser links | The About page and a hidden creator card opened GitHub, author website and `mailto:` links. | Low | Fixed: links and `OpenUrl` message removed (`abc6898`) |
| F4 | Sample request | The start screen's "Try a sample request" sent a request to `httpbin.org`, a host the user did not enter. | Low | Fixed: button and message removed |
| F5 | HTTP clients | `reqwest` (user requests) and `tokio-tungstenite` (WebSocket) are the only network clients, driven by URLs the user enters. `tests/offline_guard.rs` fails if production code names any other host. | Info | Verified |
| F6 | Git remote | Clone, fetch, pull and push run system `git` and contact the remote the user configured. They run only from the Source Control buttons (`GitMsg::Clone/Fetch/Pull/Push`), never at boot or in the background. | Info | Decided: keep as explicit user actions (S1.5) |
| F7 | Git dependencies | `rustman-engine` and the `iced-code-editor` fork were fetched from GitHub at build time. | Medium | Fixed: vendored under `vendor/`, `Cargo.lock` has no git sources (`944257a`) |
| F8 | `rustman-engine` source | No network, process or file-system APIs. | None | Verified |
| F9 | `iced-code-editor` fork | Contains an LSP client that spawns `rust-analyzer`, behind cargo feature `lsp-process`, which the app does not enable. | None while disabled | Verified |
| F10 | Dependency advisories | `cargo audit` found 30 vulnerabilities (zip, zstd, quinn, cookie, url, libsqlite3-sys, and others). After updating the lockfile, calamine 0.39, rusqlite 0.41 and zip 9, 2 remain: `quick-xml` 0.39.4, used only by the `wayland-scanner` build script on bundled protocol XML. | Was High, now None at runtime | Fixed; remaining 2 and 2 unmaintained-crate notices are ignored in `deny.toml` with reasons |
| F11 | Secrets at rest | Auth secrets are stored in plaintext in the local SQLite database. The data directory is created 0700 and files 0600 on Unix (`crates/rustman-store/src/data_dir.rs`); on Windows it relies on the user profile ACL. Secrets are stripped from Git commits and exports unless "Include secrets" is chosen. | Medium on a shared machine | Decided: no encryption now (S1.7), see below |
| F12 | TLS | A setting accepts invalid certificates. The status bar shows a "TLS checks off" chip while it is on. | Low | Accepted: explicit and visible |
| F13 | Redirects | Redirects are followed manually, capped at 10. Leaving the origin drops every header the user supplied, including `Authorization`, and the body for non-resending methods (`crates/rustman-http/src/redirect.rs`). | None | Verified (S1.8) |
| F14 | Cookies | The HTTP client keeps one in-memory cookie store for the process, shared by all requests, like a browser jar. | Low | Accepted |
| F15 | Script sandbox | The current scripting language has no file, network or process access, caps string length and nesting depth. The JavaScript engine planned in phase J5 needs its own limits (task J5.8). | Info | Verified for current engine |
| F16 | Opening files | `open::that` hands a saved response file to the OS default application. Local only, user initiated. | Low | Accepted |
| F17 | Collection variables | Collection variable values are saved with the collection, so they are included in Git commits and exports, unlike auth fields. Dynamic variables (`{{$guid}}` and similar) are generated locally. | Low | Accepted: matches Postman; keep secrets in an environment (not committed) |
| F18 | Digest and AWS Signature auth | Both are computed inside the transport (`crates/rustman-http/src/digest.rs`, `sigv4.rs`) from the request's own fields and sent only to the URL the user entered: Digest sends one retry to that same URL after its 401, SigV4 adds headers to the request being sent. No new host, no new dependency (`hmac`, `md-5` and `sha2` were already in the tree). Their secrets are stripped from Git and exports like the other credentials. | None | Verified |
| F19 | Saved examples | A saved response is kept in the request JSON and so reaches Git commits and exports. `crates/rustman-core/src/example.rs` drops `Set-Cookie`, `Authorization` and `Proxy-Authorization` headers, blanks other credential headers, JSON fields named like a token, secret, password or API key, and `Bearer` tokens in the body before the example is stored, on save and on Postman import. Other body content is kept as received and can still hold sensitive data, so the Examples tab says that examples go into Git. Compared bodies are diffed in memory and never stored. New dependency: `similar` (Apache-2.0, no I/O), checked with `cargo deny`. | Body content other than the patterns above is not scrubbed | Verified |

## Decision: secrets at rest (S1.7)

Encrypting the SQLite file with a key stored beside it adds little. A key held in the OS vault (Windows Credential Manager, macOS Keychain, Secret Service) would help, but it adds a platform-specific dependency and, on Linux, a desktop-session service that may be missing on minimal systems. Postman also stores local data unencrypted. The current protection is restrictive file permissions plus keeping secrets out of exports and commits. Revisit if the tool is used on shared machines.

## Guards

- `tests/offline_guard.rs` fails the build if production code hard-codes a host outside a short allowlist (localhost, example domains, `schema.getpostman.com`), if `Cargo.lock` has any git source, or if it contains an updater or telemetry crate.
- `deny.toml` makes `cargo deny check` fail on new advisories, unlicensed or non-permissive licenses, and any source other than crates.io.

## Still pending

- Runtime network capture on a machine with the network disabled (plan task Q7.3).
- `cargo vendor` of registry crates for a fresh offline machine.
- The two failing tests on this Windows machine (`the_identity_is_the_one_git_itself_would_commit_with`, `loopback_skips_the_environment_s_proxy_and_other_hosts_use_it`) fail because of the local environment, not these changes; confirm on a clean CI run.
