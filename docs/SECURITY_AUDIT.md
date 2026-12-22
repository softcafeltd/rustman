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
| F5 | HTTP clients | `reqwest` (user requests), `tokio-tungstenite` (WebSocket and Socket.IO), the MQTT session in `rustman_http::mqtt` and the gRPC client in `rustman_http::grpc` are the only network clients, driven by URLs the user enters. `tests/offline_guard.rs` fails if production code names any other host. | Info | Verified |
| F6 | Git remote | Clone, fetch, pull and push run system `git` and contact the remote the user configured. They run only from the Source Control buttons (`GitMsg::Clone/Fetch/Pull/Push`), never at boot or in the background. | Info | Decided: keep as explicit user actions (S1.5) |
| F7 | Git dependencies | `rustman-engine` and the `iced-code-editor` fork were fetched from GitHub at build time. | Medium | Fixed: vendored under `vendor/`, `Cargo.lock` has no git sources (`944257a`) |
| F8 | `rustman-engine` source | No network, process or file-system APIs. | None | Verified |
| F9 | `iced-code-editor` fork | Contains an LSP client that spawns `rust-analyzer`, behind cargo feature `lsp-process`, which the app does not enable. | None while disabled | Verified |
| F10 | Dependency advisories | `cargo audit` found 30 vulnerabilities (zip, zstd, quinn, cookie, url, libsqlite3-sys, and others). After updating the lockfile, calamine 0.39, rusqlite 0.41 and zip 9, 2 remain: `quick-xml` 0.39.4, used only by the `wayland-scanner` build script on bundled protocol XML. | Was High, now None at runtime | Fixed; remaining 2 and 2 unmaintained-crate notices are ignored in `deny.toml` with reasons |
| F11 | Secrets at rest | Until SV1, auth secrets were stored in plaintext in the local SQLite database, protected only by file permissions (0700/0600 on Unix, the profile ACL on Windows). SV1 seals every credential field with XChaCha20-Poly1305 under a key held in the OS keyring; see "Review: secrets at rest with the OS keyring (SV1, G4)". Secrets are still stripped from Git commits and exports unless "Include secrets" is chosen. | Low; residual risks listed in the review | Changed by SV1 (decision S1.7 reversed) |
| F12 | TLS | A setting accepts invalid certificates. The status bar shows a "TLS checks off" chip while it is on. | Low | Accepted: explicit and visible |
| F13 | Redirects | Redirects are followed manually, capped at 10. Leaving the origin drops every header the user supplied, including `Authorization`, and the body for non-resending methods (`crates/rustman-http/src/redirect.rs`). | None | Verified (S1.8) |
| F14 | Cookies | The HTTP client keeps one in-memory cookie store for the process, shared by all requests, like a browser jar. | Low | Accepted |
| F15 | Script sandbox | The current scripting language has no file, network or process access, caps string length and nesting depth. The JavaScript engine planned in phase J5 needs its own limits (task J5.8). | Info | Verified for current engine |
| F16 | Opening files | `open::that` hands a saved response file to the OS default application. Local only, user initiated. | Low | Accepted |
| F17 | Collection variables | Collection variable values are saved with the collection, so they are included in Git commits and exports, unlike auth fields. Dynamic variables (`{{$guid}}` and similar) are generated locally. | Low | Accepted: matches Postman; keep secrets in an environment (not committed) |
| F18 | Digest and AWS Signature auth | Both are computed inside the transport (`crates/rustman-http/src/digest.rs`, `sigv4.rs`) from the request's own fields and sent only to the URL the user entered: Digest sends one retry to that same URL after its 401, SigV4 adds headers to the request being sent. No new host, no new dependency (`hmac`, `md-5` and `sha2` were already in the tree). Their secrets are stripped from Git and exports like the other credentials. | None | Verified |
| F19 | Saved examples | A saved response is kept in the request JSON and so reaches Git commits and exports. `crates/rustman-core/src/example.rs` drops `Set-Cookie`, `Authorization` and `Proxy-Authorization` headers, blanks other credential headers, JSON fields named like a token, secret, password or API key, and `Bearer` tokens in the body before the example is stored, on save and on Postman import. Other body content is kept as received and can still hold sensitive data, so the Examples tab says that examples go into Git. Compared bodies are diffed in memory and never stored. New dependency: `similar` (Apache-2.0, no I/O), checked with `cargo deny`. | Body content other than the patterns above is not scrubbed | Verified |

## Decision: secrets at rest (S1.7)

Superseded by advanced-users decision 3 (2026-12-05) and implemented in SV1; the review below replaces it. The original reasoning is kept for the record.

Encrypting the SQLite file with a key stored beside it adds little. A key held in the OS vault (Windows Credential Manager, macOS Keychain, Secret Service) would help, but it adds a platform-specific dependency and, on Linux, a desktop-session service that may be missing on minimal systems. Postman also stores local data unencrypted. The current protection is restrictive file permissions plus keeping secrets out of exports and commits. Revisit if the tool is used on shared machines.

## Review: secrets at rest with the OS keyring (SV1, G4)

Reviewed 2026-12-22 against `crates/rustman-store/src/vault.rs`, its callers in the store modules, `src/app/boot.rs`, `src/services/mod.rs` and `crates/rustman-cli/src/source.rs`.

**Threat model.** The vault protects secrets in a copied or stolen `rustman.db` (backups, synced folders, a disk image, another user account reading a misconfigured profile). It does not protect against code running as the same user: such code can ask the OS keyring for the key, as Rustman does. On Linux the Secret Service collection is usually unlocked at login, so the same holds there.

**What is sealed.** Every field `rustman_core::secrets` classifies as a credential: request auth fields (bearer token, Basic and Digest passwords, API key value, JWT secret, Cookie auth string, OAuth 2.0 access token, client secret and password, AWS secret key and session token), cookie rows, the values of credential headers (`Authorization`, `Proxy-Authorization`, `Cookie`, `X-Api-Key`, `Api-Key`, `X-Auth-Token`), collection and folder auth, the initial and current values of secret-kind collection and global variables, the values of environment variables marked secret, and the same request fields of the tabs saved in the session. A value that is empty or only `{{references}}` is left as it is. Names, URLs, bodies and every other field stay plaintext, so search, rename (`json_set`) and the git store work unchanged.

**Cryptography.** XChaCha20-Poly1305 (`chacha20poly1305` 0.11, RustCrypto, pure Rust) with a random 256-bit key from the OS generator (`getrandom`) and a fresh random 192-bit nonce for every value, so nonce reuse is not a practical risk. A sealed value is `enc:v1:` followed by base64 of nonce and ciphertext with its tag; the version tag leaves room for a later format. No associated data binds a value to its row or field: someone who can write the database could move one sealed value into another field of the same data. That needs write access to the file, which already allows far worse, so it is accepted.

**Key handling.** The key is stored with `keyring` 3.6 as service `rustman`, account the first 16 bytes of SHA-256 of the canonical data directory path in hex, so two data directories never share a key: Windows Credential Manager, macOS Keychain, or Secret Service through `dbus-secret-service` (libdbus built from source, `crypto-rust` for the session encryption). A new key is written and read back before anything is sealed with it, so a keyring that drops writes is caught. In memory the key is held in `Zeroizing` buffers and wiped on drop; plaintext values, once opened, live in ordinary strings like any other request data. The database stores only `key_check`, a sealed known text, so a wrong key is told apart from a right one without storing anything derived from the key in the clear.

**Migration.** The first start with a keyring and a writable data directory copies the database with `VACUUM INTO` to `rustman.db.pre-vault` (0600 on Unix), seals every secret and writes `key_check` in one savepoint, then checkpoints the WAL and runs `VACUUM`, so the old plaintext pages do not stay behind in the file or the WAL. On failure nothing is sealed and the data stays plaintext. The copy is deleted at the next start that unlocks the vault (decision 15). Until then a plaintext copy of the secrets is on disk; this is the agreed price of recovering from a keyring lost mid-migration.

**Failure modes.**
- No keyring (decision 14): secrets stay plaintext and the status bar says so on every start. With **Require encryption** on, the app opens read-only instead of saving plaintext.
- Keyring holds no key, or the wrong key, for sealed data: the app opens read-only with "Vault key does not match this data; import the recovery key". Sealed values that cannot be opened are read as empty strings, so ciphertext is never sent as a credential.
- Keyring unreachable for sealed data: read-only with the keyring's own error.
- `rustman-cli` reads the same key and never seals or writes secrets; `--no-vault` refuses sealed data, and a missing or wrong key fails with exit code 2.

**Recovery key.** Settings, Security shows the key as base64 on request, with Copy and Hide. Copying puts it on the system clipboard, where clipboard history tools can keep it; the page says what the key unlocks. Import checks the key against `key_check` before writing it to the keyring, and the data unlocks at the next start.

**Residual risks and follow-ups.**
- History entries recorded before SV3, and all entries while **Mask secrets in history** is off, hold credentials in plaintext. With it on (the default), credential fields are masked before the entry is written; a secret typed into a URL, a param or a body is still stored as typed.
- A proxy URL with `user:password@` in Settings, Network is stored plaintext in the session.
- A plaintext value that happens to start with `enc:v1:` is treated as sealed and read as empty.
- The vault binds to the database file by the path string SQLite reports; connections opened on another spelling of the same path would not find it. Every opener in the app and the CLI builds the path the same way.
- New dependencies: `chacha20poly1305`, `keyring` (with `dbus`, `libdbus-sys`, `dbus-secret-service`, `linux-keyutils` on Linux, `security-framework` on macOS, `windows-sys` on Windows) and `zeroize`. `cargo deny check` passes for bans, licenses and sources; the advisories check fails on three `serde_json` advisories (RUSTSEC-2026-0649, -0650, -0659) that fail the same way without SV1.

## Review: HTTPS interception by the capture proxy (CP2, G4)

Reviewed 2026-12-22 against `crates/rustman-serve/src/proxy/{ca,intercept}.rs`, `crates/rustman-store/src/proxy_ca.rs` and `src/app/update/capture_ca.rs`.

**Threat model.** A system that trusts Rustman's certificate authority accepts anything its private key signs, for every site. Whoever gets that key can impersonate any server to that system. The review therefore looks at who can get the key, what it can sign, and whether trust can be added without the user knowing. As with the vault, code running as the same user is out of scope: it can ask the keyring for the vault key.

**Generation.** The authority is made with `rcgen` 0.14 on aws-lc-rs, the provider the app already links: an ECDSA P-256 key from its random generator, valid for ten years, named "Rustman Local Proxy CA" and the first eight hex digits of a hash of the data directory. It is made only when the user exports the certificate or replaces it, never at start. Two installations never share a key, and no key ships with the app.

**Limits on what it can sign.** The certificate is marked as an authority with path length 0, so it cannot create further authorities, and is limited to server authentication. It carries no name constraints, because the hosts to be captured are not known when it is made; this is the main reason the key is treated as strictly as below. Host certificates have a key of their own, one name or address, server authentication only, and one year of validity. They live in memory (500 at most) and are never stored.

**Key storage.** The private key is written to `rustman.db` only sealed with the vault (XChaCha20-Poly1305, key in the OS keyring). Without a vault, saving is refused and HTTPS capture is not available: unlike ordinary secrets (decision 14) there is no plaintext fallback. The key is never exported, logged or shown; `Debug` output leaves it out, and only the certificate goes into the exported PEM file. While the app runs the key is in ordinary memory and is not wiped when it is dropped.

**Trust.** Rustman never installs the certificate, starts no installer and runs no command that would. The user exports the PEM and adds it by hand (`docs/https-capture.md`), which also says how to remove it and recommends trusting it only in the program under test (`curl --cacert`, `NODE_EXTRA_CA_CERTS`) rather than in the whole system.

**What is decrypted.** Nothing by default. Only `CONNECT` targets on the user's host list are decrypted, and only if the capture filter records them; an empty list decrypts none. Everything else passes through as raw bytes. A client that refuses the certificate gets one failed connection; the host is then flagged, shown to the user, and passed through untouched until the settings change.

**Upstream connections.** Requests go out through the same client setup as the app's own, so the real server's certificate is verified with the user's TLS settings (extra authority, client certificate, pinned version). If the user has turned verification off for the app, it is off here too: a client behind the proxy then cannot tell a forged server from the real one. A server that fails verification gives the client a 502 and an error in the capture, never the response.

**Exposure of the proxy.** It listens on `127.0.0.1` only (G5) and refuses to connect to itself. Any local program can use it while it runs, as with any local proxy; it adds no credentials to what it forwards, except a header the user sets with a rule (CP4), which goes to every call the rule matches, whichever local program sent it. Such a rule should name its hosts. Its value is sealed in the database when it is a credential. Captures are held in memory only (decision 17).

**Replacing the authority.** "Replace certificate" makes a new key and overwrites the old row, after which the old key no longer exists in the live data (SQLite may keep its sealed bytes in free pages until they are reused). A certificate cannot be revoked in the systems that trust it: the user has to remove it, and the page says so and gives the old fingerprint.

**Residual risks.**
- A user who trusts the certificate system-wide and later loses both the data directory and the keyring's content to an attacker is open to impersonation until the certificate is removed.
- WebSocket upgrades and protocols that need trailers in requests do not work through an intercepted host; they are not a security issue.
- New dependencies: `rcgen` (with `pem`, `yasna`, `time`) and `tokio-rustls` as a direct dependency. All from crates.io, permissively licensed; checked with `cargo deny check bans licenses sources`.

## Guards

- `tests/offline_guard.rs` fails the build if production code hard-codes a host outside a short allowlist (localhost, example domains, `schema.getpostman.com`), if `Cargo.lock` has any git source, or if it contains an updater or telemetry crate.
- `deny.toml` makes `cargo deny check` fail on new advisories, unlicensed or non-permissive licenses, and any source other than crates.io.

## Still pending

- Runtime network capture on a machine with the network disabled (plan task Q7.3).
- `cargo vendor` of registry crates for a fresh offline machine.
- The two failing tests on this Windows machine (`the_identity_is_the_one_git_itself_would_commit_with`, `loopback_skips_the_environment_s_proxy_and_other_hosts_use_it`) fail because of the local environment, not these changes; confirm on a clean CI run.
