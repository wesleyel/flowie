# Releases & Packaging

The workflow command entrypoints live in [scripts/devops](../../scripts/devops/README.md).
The desktop package engine is [cargo xtask](../../xtask/README.md). From the
repository root, run `python3 -B scripts/devops/check.py` for offline pipeline
checks before editing or testing a release workflow.

All cross-repository commands are controlled via environment variables (`FLOWIE_SITE_DIR`, `FLOWIE_PRIVATE_DIR`, `FLOWIE_TAP_REPO`, `FLOWIE_REPO` — see `.env.example`).

## Desktop and release channels

Read [versioning](versioning.md) before choosing a version and
[distribution channels](distribution.md) before changing updater behavior.

| Operation | Entry point | Output |
|---|---|---|
| Manual test package | **Desktop Packages**, workflow dispatch on a branch or tag; `platform` = all, macos, windows or linux | Seven-day Actions artifacts, no release or tap update |
| RC preview | Maintainer pushes `vX.Y.Z-rc.N`, matching workspace marketing version and both changelogs | Immutable GitHub prerelease, opt-in RC channel |
| Stable | Maintainer pushes `vX.Y.Z` after verification | Immutable GitHub release, eligible for Stable and RC |
| Nightly staging | Workflow dispatch on main with `nightly=true` and all platforms; optionally daily at 18:17 UTC when `FLOWIE_ENABLE_NIGHTLY_STAGING=true` | Seven-day Actions artifacts and non-public staging manifest; no live feed, tag or release |

For a desktop RC or Stable tag, [Desktop Packages](../../.github/workflows/release.yml)
validates version and schema, builds and smoke-tests six assets (arm64 and Intel
Mac DMGs; Windows x64 installer and ZIP; Linux x86_64 AppImage and tar.gz), verifies
the complete set with `cargo xtask checksum`, attests the artifacts plus
`SHA256SUMS.txt`, uploads to a draft, then finalizes it. Only the highest Stable
SemVer may be GitHub latest; an RC never becomes latest. After publication, the
workflow requests a website rebuild, updates the independent Stable/RC cask
heads in `FLOWIE_TAP_REPO`, and runs read-only [Distribution CI](distribution-ci.md).
The site repository maintains R2 mirrors and the canonical
`updates/stable.json` / `updates/rc.json` manifests (with `latest.json` /
`candidate.json` aliases) through `scripts/sync-r2.mjs` and
`scripts/sync-upstream.mjs`.

### Before approving a tag

1. Verify the intended revision and [version/changelog](versioning.md) identities;
   run the relevant CI checks, `cargo xtask check-notes --check` and
   `cargo xtask check-formats`.
2. Run relevant native test packages and verify the release benchmark snapshot
   on the reference machine (see [performance](performance.md#recording-pre-release-snapshots)).
   Verify updater, installer and data compatibility. Treat any untested native
   or physical-device path as a known gap, not as green.
3. The maintainer alone authorizes a tag push. Verify expected asset names, checksums,
   attestations, signing status and prerelease flag. Distribution checks are
   post-publication, not a license to submit packages to another repository.
   Never move published tags or overwrite finalized assets; fix a faulty release
   with a new appropriate version.

### Signing and protected operations

Direct DMG signing uses Apple Developer ID and notarization credentials
(`APPLE_DEVELOPER_ID_*` and `APPLE_NOTARY_*`) in the protected `release` environment.
A manual test without `sign` is ad-hoc signed; requesting signing or pushing
a tag uses the protected environment. Without signing/notarization credentials,
the packager can fall back to ad-hoc signing; that is **not** a notarized
distribution package. Verify actual signing before treating an artifact as ready.
GitHub artifact attestations are build provenance, not an OS signature.

The `release` environment also holds crates.io publishing credentials; `homebrew`
holds `HOMEBREW_TAP_GITHUB_TOKEN` for tag releases. Maintain tag protection,
environment approval and narrowly scoped credentials. Never test by invoking
publish scripts locally or echoing secret values.

Nightly embeds `X.Y.Z-nightly.YYYYMMDD.RUN_NUMBER.RUN_ATTEMPT` and the source SHA,
emits six assets, `SHA256SUMS.txt` and `nightly-staging.json`
(`published:false`, without public URLs). There is no public Nightly publisher
or Nightly cask. Signing remains an explicitly approved manual option, not a
requirement for credential-free scheduled staging.

## Docker image (`flowie-server`)

`.github/workflows/docker.yml` publishes `ghcr.io/<owner>/flowie-server` for `linux/amd64` and `linux/arm64`:

- Pull requests: build and smoke-test only.
- Pushes to `main` that touch the server or its crates: the `main` tag.
- `vX.Y.Z`: `X.Y.Z`, `X.Y`, `X` and (when it is the highest stable SemVer tag) `latest`. `vX.Y.Z-rc.N`: only `X.Y.Z-rc.N`.

## Website and browser app (`flowie.org`)

The public website and bilingual documentation live in the companion website repository (`$FLOWIE_SITE_DIR`) and deploy on Cloudflare Pages at <https://flowie.org/> (browser preview at <https://flowie.org/app/>).

- `.github/workflows/pages.yml` builds `web/dist` (`cargo xtask web build`), uploads `flowie-web-dist.tar.gz` to the rolling `web-preview` GitHub prerelease on `main`, deploys legacy GitHub Pages redirects and uses [the site-sync entrypoint](../../scripts/devops/shared/sync-site.sh) with `FLOWIE_SITE_DEPLOY_HOOK` and/or `FLOWIE_SITE_DISPATCH_TOKEN` when configured to request the Cloudflare Pages rebuild.
- `.github/workflows/release.yml` calls the same site-sync entrypoint after desktop publication to refresh `/download/`, `/changelog/`, and `/dev/performance/`.
- **Pre-release benchmark snapshots**: before tagging a release, run `python3 scripts/bench/record.py --version X.Y.Z --summary-en "…" --summary-zh "…"` (`scripts/bench/record.py`, see [docs/dev/performance.md](performance.md)) on the reference Apple M4 machine to execute `large_outline` (`scale=5` & `scale=20`), `super_outline`, `sync_outline`, and `scripts/bench/wikipedia.py` (`hyperfine`) and upsert the versioned entry in `docs/dev/benchmarks.json` (validated via `python3 scripts/bench/record.py --check`). `$FLOWIE_SITE_DIR/scripts/sync-upstream.mjs` pulls `docs/dev/benchmarks.json` into the interactive multi-version `/dev/performance/` dashboard at build time.
- Local website build against this checkout:
  ```bash
  FLOWIE_REPO="$PWD" npm --prefix "$FLOWIE_SITE_DIR" run build
  ```

## Crates.io libraries

Five workspace crates (`midrank`, `mathglyph`, `outlinemd`, `scrollmap`, `treeloom`) are dual-licensed (`MIT OR Apache-2.0`) and released independently to crates.io on their own SemVer cadence:

- **Maintainer CLI** (`cargo xtask crate`):
  - `status`: show each crate's current version, latest `<crate>-v*` tag, and changed files since that tag.
  - `check [<crate>...]`: run full verification (`cargo xtask crate check`).
  - `bump <crate> <version>`: update `crates/<crate>/Cargo.toml`, the single-line inline dependency in root `Cargo.toml`, `crates/<crate>/CHANGELOG.md`, and `Cargo.lock`.
  - `notes <crate> [<version>]`: extract release notes from `crates/<crate>/CHANGELOG.md`.
  - `tag <crate>`: verify a clean working tree and passing checks, create an annotated `<crate>-v<version>` tag, and print the `git push` command (never pushes automatically).
  - `publish <crate> [--dry-run]`: run `cargo publish --locked -p <crate> [--dry-run]` locally.
- **Tags**: standalone crate releases always use `<crate>-vX.Y.Z` (or `<crate>-vX.Y.Z-rc.N`) — never `v*`, which is reserved for Flowie desktop and Docker releases.
- **Workflow** (`.github/workflows/crates.yml`): triggers on `<crate>-v*` tag pushes or manually via `workflow_dispatch` (select a crate or `all`, optionally enabling `publish` for a single crate on `main`). It verifies the target crate(s) with `cargo xtask crate check`, publishes to crates.io using `CRATES_IO_TOKEN` (or `CARGO_REGISTRY_TOKEN`) when set or GitHub OIDC Trusted Publishing (`rust-lang/crates-io-auth-action@v1`) otherwise, and creates a non-latest GitHub Release on tag pushes. Locally, `cargo xtask crate publish` also picks up `CRATES_IO_TOKEN` from `.env` when `CARGO_REGISTRY_TOKEN` is unset.

## Apple App Store and TestFlight (separate from GitHub desktop releases)

The Mac/iOS App Store metadata, screenshot capture/framing, signed `.pkg` /
`.ipa` scripts and fastlane lanes live in the private release repository
(`FLOWIE_PRIVATE_DIR`). They reference this checkout through `FLOWIE_REPO`.
The public repository does **not** currently submit an iOS or Mac App Store
build from the Desktop Packages workflow. Developer ID notarization of the
direct Mac DMG is not App Store signing.

The public source describes the existing product: bundle ID
`flowie.spokey.cn` and iOS extension targets `.JournalControl` and `.Share`
in [Project.swift](../../apple/FlowieApp/Project.swift), the existing App Store
listing, and the iOS 26 deployment target. The public
[Apple build script](../../scripts/apple/build-ios-ffi.sh) builds the Rust
XCFramework and Swift bindings. The public macOS CI exercises
[Swift FFI smoke](../../scripts/apple/ffi-swift-smoke.sh) and
[package checks](../../scripts/apple/package-check.sh) without store credentials;
these do not certify an iOS device or store submission.

### Local packaging

With access to the private checkout, consult its actual scripts and lane options
before use. For example, the existing Mac local packaging entrypoint is:

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
FLOWIE_REPO="$PWD" "$FLOWIE_PRIVATE_DIR/scripts/package-appstore.sh" --local
```

The corresponding iOS packaging entrypoint is
`$FLOWIE_PRIVATE_DIR/scripts/package-ios.sh`. Verify the private script's local-only
options before running it; do not assume invocation is a dry run. For screenshot
framing and headless showcase recording use the private repository's
`scripts/macos.py`, `scripts/ios.py` and `scripts/demo_gif.py`. Upload and R2 media
publication are separate approved operations.

### Prerequisites for future store CI

This is an automation plan, not an existing public job or a promise to upload
an RC. Keep it separate from direct desktop release and read-only distribution
checks.

| Requirement | What the maintainer needs |
|---|---|
| Store account | Existing app records, active agreements and team; confirm bundle IDs, entitlements and provisioning for the app and shipped extensions |
| Upload access | [App Store Connect API key](https://developer.apple.com/help/app-store-connect/get-started/app-store-connect-api/) with the least role needed (upload vs. TestFlight distribution/review), issuer ID, key ID and private key |
| Signing | [App Store distribution certificates](https://developer.apple.com/help/account/certificates/certificates-overview/) and [provisioning profiles](https://developer.apple.com/help/account/provisioning-profiles/create-an-app-store-provisioning-profile/); Mac installer signing for the Store package, distinct from direct Developer ID signing |
| Runner and private tooling | macOS runner, required [Apple SDK](https://developer.apple.com/support/upcoming-requirements/), Rust, Tuist, pinned fastlane/Bundler and a narrowly scoped read-only credential for the private checkout |
| Release gate | Protected environment/tag or manual maintainer approval, temporary keychain/profiles; enter credentials only in secured settings, never in chat, source or artifacts |

For a future approved pipeline, first build/validate a signed package,
then upload the exact approved revision to App Store Connect. GitHub
`v1.3.1-rc.1` maps to numeric Apple marketing version `1.3.1` plus a unique,
monotonically increasing build number; put the RC identity in test notes and CI
records. Do not reuse the desktop git-commit-count build value blindly on retries.
Use a store-eligible binary for a candidate that might be promoted. Map RC to
[optional TestFlight testing](https://developer.apple.com/help/app-store-connect/test-a-beta-version/testflight-overview/)
and Stable to separately approved
[App Review](https://developer.apple.com/help/app-store-connect/manage-submissions-to-app-review/submit-an-app).
Do not submit or enable external distribution automatically just because GitHub
CI passed; Apple processing, beta review and App Review have their own gates.
A tested build can be promoted only if its exact binary is appropriate for
the final release. See [GitHub's Xcode signing guide](https://docs.github.com/en/actions/how-tos/deploy/deploy-to-third-party-platforms/sign-xcode-applications)
and [fastlane's App Store Connect API guide](https://docs.fastlane.tools/app-store-connect-api/).
