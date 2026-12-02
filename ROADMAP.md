# Roadmap

What the maintainers plan to build next. Nothing here is a promise or a date. Priorities change with contributions and feedback; [open an issue](https://github.com/softcafeltd/rustman/issues/new?template=feature_request.yml) or start a [discussion](https://github.com/softcafeltd/rustman/discussions) to influence them. Detailed, task-level plans live in [docs/plan](docs/plan).

## Goal

The best free, offline-first alternative to Postman: native, fast, account-free, with no telemetry, compatible with the files and scripts people already have.

## Now

- **Offline Postman parity.** Finish the parity suite and offline verification: real Postman collections as fixtures, a packet capture proving no outside traffic, and a run on more than one platform. See [docs/plan/offline-postman.md](docs/plan/offline-postman.md) (phases J5 and Q7).
- **Usability round.** Variable safety, the in-app collection runner and network robustness (proxy, custom CA, client certificates). See [docs/plan/usability-round.md](docs/plan/usability-round.md).
- **Variables everywhere.** Colour, hover, edit and inline create of `{{variables}}` in every field, including the body editor. See [docs/plan/variable-everywhere.md](docs/plan/variable-everywhere.md).

## Next

- **Saved flows.** A named chain of requests that runs start to finish and carries values from one response into the next, sharing the runner used by the app and `rustman-cli`.
- **Finish the Git story.** Optional commit on save, a `.gitignore` at init, one file per request so reordering stops rewriting a whole collection, conflict handling in the app, stable ordering, and secrets in query params.
- **More import and export.** Map OpenAPI security schemes to auth, then HAR import, and HAR or OpenAPI export.
- **Deterministic variable resolution.** Recursive substitution with cycle detection.
- **Scripting engine.** More of the Postman sandbox in order of need: `pm.response.to.have.jsonSchema`, `pm.iterationData` and the remaining CryptoJS ciphers. Every addition gets a test and an entry in the supported list.
- **CLI in the release archives.** Ship `rustman-cli` next to the app.

## Later

- GraphQL schema awareness: autocomplete and validation from a fetched schema.
- gRPC support.
- Code generation beyond cURL.
- Browser capture into a flow. It needs an external browser and a proxy or a DevTools-protocol hook, because Rustman has no embedded webview.
- A script formatter.

## Project health

- Put the app package on `[workspace.lints]`, so CI enforces `fmt` and `clippy` for it as it does for the library crates.
- Defer startup work: build editors for restored tabs on demand and move the font fallback and syntax setup off the UI thread.
- Ship the SIL Open Font License text for JetBrains Mono in `assets/fonts` and list it in [NOTICE.md](NOTICE.md).
- Publish a project site at `softcafeltd.github.io/rustman`, built from [docs](docs).
- Run `cargo audit` and `cargo deny check` on a schedule in CI.

## Out of scope

These conflict with the project's invariants (see [GOVERNANCE.md](GOVERNANCE.md)) and will not be accepted: accounts or sign-in, telemetry or analytics, automatic update checks, and cloud sync operated by the project.
