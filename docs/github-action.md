Inspect this repository to identify the Rust desktop framework being used (e.g., Tauri, egui, iced, Slint, Dioxus) and check the project structure in `Cargo.toml`. 

Based on what you find, create a complete, production-ready GitHub Actions workflow at `.github/workflows/test-release.yml` that meets all of the following requirements:

1. **Trigger:** Run automatically on every push to the `test-release` branch (add a placeholder comment showing me where to change the branch name if needed). Include `[skip ci]` handling so version-bump commits made by the workflow do not trigger an infinite loop.
2. **Permissions:** Explicitly configure `contents: write` permissions so the workflow can push version bumps, create tags, and publish GitHub Releases.
3. **Auto-Versioning:** 
   - Create an initial job that reads the current version from `Cargo.toml` (and `package.json` or `tauri.conf.json` if applicable).
   - Automatically increment the patch version (e.g., `0.1.0` -> `0.1.1`).
   - Update the version across all relevant config files, commit the change with `[skip ci]`, create a git tag (e.g., `v0.1.1`), and push both the commit and tag back to the testing branch.
   - Output the new version string so downstream build jobs can use it.
4. **Multi-OS Build & Packaging Matrix:** 
   - Run builds in parallel across Windows (`windows-latest`), Linux (`ubuntu-latest`), and macOS (`macos-latest` for Apple Silicon and `macos-13` for Intel, or a universal binary if supported by the framework).
   - Install any required OS-level system dependencies (especially Linux `apt` libraries needed by this specific GUI framework).
   - Use Rust caching (`Swatinem/rust-cache`) to speed up builds.
   - Package the application into proper native installable files (e.g., `.msi`/`.exe` for Windows, `.deb`/`.AppImage` for Linux, `.dmg`/`.app` for macOS) using the appropriate bundler for this project's framework (such as `tauri-action`, `cargo-packager`, or `cargo-bundle`). If the project doesn't have a bundler configured yet, add the necessary configuration files/dependencies to the repo as well.
5. **GitHub Release & Asset Upload:**
   - Create a GitHub Release (marked as a pre-release since this is a test branch) associated with the newly created version tag.
   - Upload all generated installable files from all operating systems directly to that GitHub Release so they are ready for download.

Please create the workflow file, apply any necessary bundler configurations to the repo, and explain any GitHub repository settings (like Workflow Read/Write permissions) I need to enable.
