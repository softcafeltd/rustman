# Plan: release on every push to master

> Living document. Update the status of each phase as work lands. Legal status values: `NOT STARTED` / `IN PROGRESS` / `BLOCKED` / `IN REVIEW` / `DONE`.
> A phase cannot be marked `DONE` until every exit-criteria box in it is ticked.
> Task IDs are stable once published; do not renumber.

Last updated: 2026-12-04
Overall: 0 / 4 phases done (R1 and R3 in review)

## Progress dashboard

### Track R: release pipeline

| Phase | Name | Status | Blocks other work | Depends on |
|---|---|---|---|---|
| R1 | Rewrite release workflow and docs | IN REVIEW | R2, R3 | none |
| R2 | First live run on GitHub | NOT STARTED | none | R1 |
| R3 | Code signing in the workflow (macOS + Windows) | IN REVIEW | R4 | R1 |
| R4 | First signed release | NOT STARTED | none | R3, G3, G4 |

### Gates

| Gate | Condition | Status |
|---|---|---|
| G1 | Plan approved by maintainer | not met |
| G2 | Maintainer OK to push to `origin/master` | not met |
| G3 | Apple: company enrolled in Apple Developer Program as an Organization, Developer ID Application certificate and App Store Connect API key created, secrets added to GitHub | not met |
| G4 | Azure Artifact Signing (formerly Trusted Signing): company identity validated, account and certificate profile created, GitHub OIDC federated credential configured, secrets added to GitHub | not met |

### Company actions (outside the repo)

These are done by SoftCafe IT Solution Ltd, not in code. They gate R4, not R3: the workflow is written so signing switches on by itself once the secrets exist.

| ID | Action | For | Status |
|---|---|---|---|
| C1 | Get a D-U-N-S number for SoftCafe IT Solution Ltd (free, about 1-2 weeks) | G3 | NOT STARTED |
| C2 | Enroll in the Apple Developer Program as an Organization (about USD 99/year) | G3 | NOT STARTED |
| C3 | Create a Developer ID Application certificate; export it as `.p12` with a password | G3 | NOT STARTED |
| C4 | Create an App Store Connect API key (Team key, Developer role); note key ID and issuer ID, download the `.p8` | G3 | NOT STARTED |
| C5 | Check Azure Artifact Signing eligibility for the company (country, organisation age) before paying | G4 | NOT STARTED |
| C6 | Create an Azure subscription, an Artifact Signing account (Basic tier) and note its region endpoint | G4 | NOT STARTED |
| C7 | Complete Public Trust identity validation for SoftCafe IT Solution Ltd; create a Public Trust certificate profile | G4 | NOT STARTED |
| C8 | Create a Microsoft Entra app registration, add a federated credential for `repo:softcafeltd/rustman:ref:refs/heads/master`, grant it the `Artifact Signing Certificate Profile Signer` role on the account | G4 | NOT STARTED |
| C9 | Add the GitHub secrets listed in R3.1 | G3, G4 | NOT STARTED |

## Context

The project needs `master` to be the publish branch: every push to GitHub should test the code, build Rustman for Windows, Linux and macOS, and publish a GitHub release with three downloadable files.

Unsigned builds show "Unknown publisher" (Windows) and "cannot verify the developer" (macOS). The company name already sits in the binary metadata (`build.rs:24-26` sets `CompanyName`, `Cargo.toml:6` sets `authors`), but both operating systems show the publisher only from a code signature. Signing with certificates issued to SoftCafe IT Solution Ltd makes the company the named publisher/developer.

### Audit findings

- `.github/workflows/release.yml:3-11` triggers only on `v*` tag push or manual dispatch. Pushes to `master` never produce a release.
- `.github/workflows/release.yml:68-82` creates the release up front, then each build job uploads its own file (`:153-157`, `:266-272`, `:314-318`). A failed build leaves a published, half-filled release.
- `.github/workflows/release.yml:91-100`, `:281-287` build aarch64 Linux and Windows too; `:198-201` adds a macOS `.tar.gz` labelled "for in-app self-update", which no longer exists (`docs/SECURITY_AUDIT.md:14`). Result: 6 archives plus `SHA256SUMS`, not 3.
- `.github/workflows/release.yml` runs no tests; `.github/workflows/ci-iced.yml:74-94` does, but nothing ties a release to a green test run.
- `.github/workflows/release.yml:25-66` already has a sound version script (strips leading `v`, validates semver). Reuse it.
- Origin has both `master` (default HEAD, all recent work) and a stale `main`.
- `Cargo.toml` version is `0.4.0`, and tag `v0.4.0` already exists on origin (upstream's 0.4.0). The first run will therefore publish a pre-release `v0.4.0-build.<N>`, not a stable release; bump `Cargo.toml` (for example to `0.5.0`) to cut the first SoftCafe stable release. Origin has a stray `vv0.3.13` tag from the bug the version script now guards against.
- `readme.md:177-185` lists 5 downloads and a `SHA256SUMS` file; `GOVERNANCE.md:34` promises a `SHA256SUMS` file per release.

## Decisions log

| # | Decision | Rationale | Status |
|---|---|---|---|
| 1 | Publish branch is `master`; `origin/main` left untouched | It is the default branch and holds all current work | AGREED |
| 2 | Version from `Cargo.toml`. If tag `v<version>` is absent, publish a stable release `v<version>` marked latest; otherwise publish prerelease `v<version>-build.<run_number>` | Every push gets a download; bumping `Cargo.toml` is the one deliberate act that cuts a stable release | AGREED |
| 3 | Exactly 3 files: `rustman-windows-x86_64.zip`, `rustman-linux-x86_64.tar.gz`, `Rustman-macos-universal.dmg` | Requested; the macOS universal binary covers Intel and Apple Silicon | AGREED |
| 4 | Release waits for `cargo test --workspace --all-targets` | A failing test must never ship | AGREED |
| 5 | SHA-256 hashes go in the release notes, not a 4th file | Keeps downloads at 3 while keeping the verifiability `GOVERNANCE.md` promises | PROPOSED |
| 6 | Builds upload workflow artifacts; one final job creates the release with all 3 files at once | All-or-nothing: no half-filled releases | PROPOSED |
| 7 | Drop the `push: tags` trigger; keep `workflow_dispatch` | The workflow now makes its own tags; a tag pushed by hand would duplicate a release | PROPOSED |
| 8 | `ci-iced.yml` unchanged | It still lints PRs; tests running twice on a `master` push is an accepted cost | PROPOSED |
| 9 | Windows signing uses Azure Artifact Signing (formerly Trusted Signing), action `azure/artifact-signing-action@v2` | Chosen by the maintainer; about USD 10/month, keys stay in Microsoft's HSM, official GitHub Action | AGREED |
| 10 | macOS signing uses Developer ID + notarization with an App Store Connect API key | Only way to open with no Gatekeeper warning outside the App Store; API key avoids storing an Apple ID password | AGREED |
| 11 | Azure login through GitHub OIDC (federated credential), no client secret | Nothing long-lived to leak or rotate | PROPOSED |
| 12 | Signing steps run only when a repository variable is set (`vars.APPLE_TEAM_ID`, `vars.AZURE_SIGNING_ACCOUNT`) | Releases keep shipping unsigned until the company finishes C1-C9; no broken builds in between | PROPOSED |
| 13 | Only pushes to `master` and dispatch from `master` sign | The federated credential is scoped to `refs/heads/master`; PR builds never touch signing secrets | PROPOSED |
| 14 | No entitlements file for macOS unless notarization or launch needs one | Rustman is a plain network client with no JIT or sandbox; add entitlements only on evidence | PROPOSED |
| 15 | Linux stays unsigned | Linux desktops show no publisher warning; hashes in release notes cover integrity | PROPOSED |

## Phase R1: Rewrite release workflow and docs

Status: IN REVIEW · Blocks: R2, R3 · Depends on: G1 · Est: 1-2 h

- [x] R1.1 Copy this plan to `docs/plan/release-on-push.md`.
- [x] R1.2 `release.yml` triggers: `push: branches: [master]` and `workflow_dispatch` (keep the optional `version` input). Remove `push: tags`. Top-level `permissions: contents: read`. `concurrency: { group: release, cancel-in-progress: false }` so two quick pushes cannot race on the tag check.
- [x] R1.3 Job `version` (ubuntu): reuse the existing version script. Add: `git ls-remote --exit-code --tags origin "refs/tags/v$BASE"`; absent gives `VERSION=$BASE`, `prerelease=false`; present gives `VERSION=$BASE-build.$GITHUB_RUN_NUMBER`, `prerelease=true`. A dispatch input always wins and is stable. Outputs `version`, `tag`, `prerelease`. Creates no release.
- [x] R1.4 Job `test` (ubuntu): same steps as `ci-iced.yml` test job (apt deps, stable toolchain, `Swatinem/rust-cache`, `cargo test --workspace --all-targets`).
- [x] R1.5 Jobs `build-windows` (windows-latest), `build-linux` (ubuntu-latest), `build-macos` (macos-latest; `macos-15-intel` since 2026-12-23, because no ARM machine was free within GitHub's 15 minutes): `needs: version`, run in parallel with `test`. Keep the current version patch, Linux tarball contents (binary, icon, desktop entry, installer), macOS lipo, `.app` bundle, `.icns` and `create-dmg` steps. Remove the aarch64 matrix rows and the macOS `.tar.gz`. Replace the release upload with `actions/upload-artifact@v4`, `if-no-files-found: error`.
- [x] R1.6 Job `publish` (ubuntu): `needs: [version, test, build-windows, build-linux, build-macos]`, `permissions: contents: write`. `actions/download-artifact@v4` with `merge-multiple: true`; `sha256sum` the 3 files into the body; one `softprops/action-gh-release@v2` call with `tag_name`, `target_commitish: ${{ github.sha }}`, `prerelease`, `make_latest` (true only when stable), `generate_release_notes: true`, `files` = the 3 archives.
- [x] R1.7 Remove the `checksums` job.
- [x] R1.8 `readme.md` Download section: 3-row table; say hashes are in each release's notes and that prereleases are per-push builds.
- [x] R1.9 `GOVERNANCE.md:34`: releases are published automatically on push to `master`; a stable release is cut by bumping the `Cargo.toml` version; checksums are in the release notes.
- [x] R1.10 `CHANGELOG.md` Unreleased entry.
- [x] R1.11 Validate the workflow (`actionlint` if installed, otherwise a YAML parse). actionlint was not available locally; YAML parse passed. Run actionlint in review.
- [x] R1.12 Commit with DCO sign-off (`git commit -s`) on branch `dev`. No push. Landed together with R3.10 in one commit, `ci: publish signed releases on every push to master`, because both change the same workflow file.

Exit criteria:
- [x] `release.yml` has exactly 6 jobs (`version`, `test`, 3 builds, `publish`); `publish` is the only one with `contents: write`.
- [x] Only `publish` creates the release; it needs `test` and all 3 builds.
- [x] Workflow passes `actionlint` or a YAML parse.
- [x] readme, GOVERNANCE and CHANGELOG match the new behaviour.

## Phase R2: First live run on GitHub

Status: NOT STARTED · Blocks: none · Depends on: R1, G2 · Est: 30 min (mostly CI time)

- [ ] R2.1 Maintainer pushes `master`.
- [ ] R2.2 Actions shows `version`, `test`, 3 builds, `publish` green.
- [ ] R2.3 Because `v0.4.0` already exists, the first run publishes pre-release `v0.4.0-build.<N>` with the 3 files and hashes in its notes; `releases/latest` is unchanged.
- [ ] R2.4 Bump `Cargo.toml` to the next version (for example `0.5.0`) and push: a stable release `v0.5.0` is published and marked latest. The push after it produces pre-release `v0.5.0-build.<N>`.
- [ ] R2.5 Download each file, check its hash against the notes, launch on each OS.

Exit criteria:
- [ ] R2.2 to R2.5 all ticked.

## Phase R3: Code signing in the workflow (macOS + Windows)

Status: IN REVIEW · Blocks: R4 · Depends on: R1 · Est: 2-3 h

Can be written and merged before the company finishes C1-C9: every signing step is skipped while its repository variable is empty (decision 12).

- [x] R3.1 Document the GitHub settings in this file and in `docs/DEVELOPMENT.md` (release section).
  - Repository variables (not secret): `APPLE_TEAM_ID`, `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID`, `AZURE_SIGNING_ENDPOINT` (for example `https://eus.codesigning.azure.net/`), `AZURE_SIGNING_ACCOUNT`, `AZURE_CERT_PROFILE`.
  - Repository secrets: `APPLE_CERT_P12_BASE64`, `APPLE_CERT_PASSWORD`, `APPLE_API_KEY_P8_BASE64`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER_ID`.
- [x] R3.2 `build-windows`: add `permissions: id-token: write` (needed for OIDC). After `cargo build --release`, when `vars.AZURE_SIGNING_ACCOUNT != ''`:
  - `azure/login@v2` with `client-id`, `tenant-id`, `subscription-id` from the variables (OIDC, no secret).
  - `azure/artifact-signing-action@v2` (the product was renamed from Trusted Signing to Artifact Signing) on `target\release\rustman.exe` with `endpoint`, `signing-account-name`, `certificate-profile-name`, `file-digest: SHA256`, `timestamp-rfc3161: http://timestamp.acs.microsoft.com`, `timestamp-digest: SHA256`, `exclude-environment-credential: true` (the Azure CLI login from `azure/login` is used).
  - Verify: `Get-AuthenticodeSignature target\release\rustman.exe` must report `Status = Valid` and a signer subject containing `SoftCafe IT Solution Ltd`; fail the job otherwise.
  - Then zip as in R1.5. The timestamp is mandatory: Artifact Signing certificates live only days, and the timestamp keeps the signature valid after expiry.
- [x] R3.3 `build-macos`: add `NSHumanReadableCopyright` (`© SoftCafe IT Solution Ltd`) to the generated `Info.plist`.
- [x] R3.4 `build-macos`, when `vars.APPLE_TEAM_ID != ''`, before `create-dmg`:
  - Create a temporary keychain with a random password generated in the step, import the `.p12`, run `security set-key-partition-list` so `codesign` can use it without a prompt, add it to the search list.
  - `codesign --force --options runtime --timestamp --sign "Developer ID Application: SoftCafe IT Solution Ltd ($APPLE_TEAM_ID)" Rustman.app`.
  - `codesign --verify --strict --verbose=2 Rustman.app`.
- [x] R3.5 `build-macos`, same condition, after `create-dmg`:
  - `codesign --timestamp --sign "<same identity>" Rustman-macos-universal.dmg`.
  - Write the `.p8` from the secret to a temp file; `xcrun notarytool submit Rustman-macos-universal.dmg --key <p8> --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER_ID" --wait`. On failure, print `xcrun notarytool log <submission-id>` and fail the job.
  - `xcrun stapler staple Rustman-macos-universal.dmg`, then `spctl --assess --type open --context context:primary-signature -v Rustman-macos-universal.dmg` must pass.
- [x] R3.6 `build-macos`: an `if: always()` step deletes the temporary keychain and the `.p8` / `.p12` files.
- [x] R3.7 Pass a `signed` output from each build job to `publish`; the release body says which downloads are signed ("Signed by SoftCafe IT Solution Ltd" or "Unsigned build").
- [ ] R3.8 `readme.md` Download section: remove the "right-click, Open" advice once signing is live (done in R4.4, not before).
- [x] R3.9 `CHANGELOG.md` entry; validate the workflow as in R1.11.
- [x] R3.10 Committed together with R1.12 (see there). No push.

Exit criteria:
- [x] With no signing variables set, the workflow produces the same unsigned release as R1 (checked by a run on GitHub or by reading every `if:`).
- [x] No secret is echoed; `.p12`, `.p8` and the keychain are removed in an `if: always()` step.
- [x] Only `build-windows` has `id-token: write`; only `build-macos` reads Apple secrets.
- [x] Workflow passes `actionlint` or a YAML parse.

## Phase R4: First signed release

Status: NOT STARTED · Blocks: none · Depends on: R3, G3, G4 · Est: 1 h (after company actions)

- [ ] R4.1 Company completes C1-C9; maintainer ticks G3 and G4.
- [ ] R4.2 Push to `master` (or dispatch); both signing paths run and pass.
- [ ] R4.3 On a clean Windows machine, the downloaded `rustman.exe` shows publisher `SoftCafe IT Solution Ltd` in Properties > Digital Signatures and in the SmartScreen dialog.
- [ ] R4.4 On a clean Mac, the downloaded dmg opens and Rustman launches with no Gatekeeper warning; update the readme (R3.8).
- [ ] R4.5 Record any SmartScreen "Windows protected your PC" warning in the risks section; it fades as download reputation builds.

Exit criteria:
- [ ] R4.2 to R4.4 ticked.
- [ ] `codesign -dv --verbose=4` on the installed app shows `Authority=Developer ID Application: SoftCafe IT Solution Ltd` and a notarization ticket.

## Verification

| Claim | How to check | Status |
|---|---|---|
| Push to `master` produces a release | Actions run after push | not checked |
| Failing test blocks the release | Push a deliberately failing test on a throwaway branch, run via dispatch, confirm `publish` is skipped | not checked |
| Stable vs prerelease selection works | First run `v0.4.0`, second run `-build.N` | not checked |
| Exactly 3 files per release | Release page | not checked |
| Hashes in notes match files | `sha256sum` / `Get-FileHash` on downloads | not checked |
| Unsigned path unchanged without signing variables | Run before G3/G4 are met | not checked |
| Windows exe signed by the company | `Get-AuthenticodeSignature` in CI and Properties > Digital Signatures | not checked |
| macOS dmg signed, notarized and stapled | `spctl --assess` in CI; launch on a clean Mac | not checked |

Manual smoke checklist:
- [ ] Windows: unzip, run `rustman.exe`; after R4, publisher shows SoftCafe IT Solution Ltd.
- [ ] Linux: untar, run `install-desktop-entry.sh`, launch from the app menu with its icon.
- [ ] macOS: open the dmg, drag to Applications, launch (before R4: right-click, Open; after R4: no warning).

## Risks and notes

- Every push, docs-only included, makes a prerelease; they accumulate. No auto-pruning.
- Runs share one concurrency group: a run waits for the one in progress, and if several pushes queue up, GitHub keeps only the newest pending run, so an intermediate push can be skipped.
- `0.4.0-build.N` sorts below `0.4.0` in semver; the tag is unique per run, so the ordering is cosmetic.
- Until R4, macOS and Windows builds are unsigned; Gatekeeper and SmartScreen will warn.
- A signed Windows build can still show SmartScreen's "Windows protected your PC" until the publisher builds download reputation (weeks). EV certificates no longer skip this, so it is not a reason to change provider.
- Azure Artifact Signing has eligibility rules on organisation country and age (C5); if the company does not qualify, fall back to an OV certificate with cloud signing (SSL.com eSigner or DigiCert KeyLocker) and redo R3.2 only.
- Apple enrollment needs the D-U-N-S number first (C1); it is the longest lead time, so start it first.
- Prices and eligibility change; confirm on the Apple and Microsoft sites before paying.
- The stray `vv0.3.13` tag is harmless; the maintainer may delete it.

## Critical files

- `.github/workflows/release.yml`
- `.github/workflows/ci-iced.yml` (reference only)
- `readme.md`
- `GOVERNANCE.md`
- `CHANGELOG.md`
- `packaging/linux/` (shipped in the Linux tarball, unchanged)
- `build.rs` (Windows `CompanyName` metadata, already set; unchanged)
- `docs/DEVELOPMENT.md` (release and signing setup section, R3.1)
- `docs/plan/release-on-push.md` (new)
