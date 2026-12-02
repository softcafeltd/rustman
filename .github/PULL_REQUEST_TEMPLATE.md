## What and why

<!-- What does this change, and why? Link the issue: Fixes #123 -->

## Checklist

- [ ] Every commit is signed off (`git commit -s`), see CONTRIBUTING.md
- [ ] Tests added or updated, and `cargo test --workspace --all-targets` passes
- [ ] `cargo fmt --check` and `cargo clippy -- -D warnings` pass for the crates I changed
- [ ] No new outside hosts, telemetry, or git dependencies; `tests/offline_guard.rs` passes
- [ ] Golden fixtures unchanged, or the format change is explained above
- [ ] Documentation and `CHANGELOG.md` (Unreleased) updated
- [ ] If AI tools helped, I reviewed and understand every line
