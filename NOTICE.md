# Notice

Rustman is maintained by **SoftCafe IT Solution Ltd** ([softcafesolution.com](https://softcafesolution.com/)) and released under the [MIT License](LICENSE).

## Origin

This repository is a fork of [rust-man-org/rustman](https://github.com/rust-man-org/rustman), created by **Animesh Chaudhri** and contributors and released under the MIT License. The fork point is upstream commit `d47e1df` (`fix: optimize leading_escapes function using as_chunks for better performance`).

The upstream copyright notice is kept in [LICENSE](LICENSE) next to SoftCafe's, as the MIT License requires. Upstream authors keep the copyright in the work they contributed. Everything since the fork point is the work of SoftCafe IT Solution Ltd and its contributors, and is released under the same license. The full upstream history is preserved in this repository's git log.

## Bundled third-party material

| Component | Where | Author | License |
|---|---|---|---|
| iced-code-editor 0.3.13 (editor widget) | `vendor/iced-code-editor` | LuDog71 and contributors; snapshot from the `iced-code-editor-rustman` fork | MIT, see `vendor/iced-code-editor/LICENSE` |
| Noto Sans (Regular, Medium) | `assets/fonts` | The Noto Project Authors | Apache License 2.0, see `assets/fonts/LICENSE` |
| Lucide icon font | `assets/fonts` | Lucide Icons and Contributors, Cole Bemis | ISC and MIT, see `assets/fonts/LICENSE` |
| JetBrains Mono (Regular) | `assets/fonts` | The JetBrains Mono Project Authors | SIL Open Font License 1.1. The license text is not yet in `assets/fonts/LICENSE`; see [ROADMAP.md](ROADMAP.md) |

## Dependencies

Rustman is built on open source crates, among them [iced](https://github.com/iced-rs/iced), [reqwest](https://github.com/seanmonstar/reqwest), [tokio](https://github.com/tokio-rs/tokio), [boa](https://github.com/boa-dev/boa), [syntect](https://github.com/trishume/syntect), [rusqlite](https://github.com/rusqlite/rusqlite) and [git2-rs](https://github.com/rust-lang/git2-rs). Each is used under its own license. `deny.toml` lists the licenses the project accepts, and `cargo deny check licenses` verifies the full dependency tree against it.

## Trademarks

"Postman" is a trademark of Postman, Inc. Rustman is an independent project, is not affiliated with or endorsed by Postman, Inc., and mentions Postman only to describe the file formats and APIs it is compatible with.
