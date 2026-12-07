# Releases & Packaging

## Desktop releases and Homebrew

- **Test packages**: run **Desktop Packages** (`.github/workflows/release.yml`) manually on a branch or tag; it uploads workflow artifacts and publishes nothing.
- **Releases**: push a `vX.Y.Z` or `vX.Y.Z-rc.N` tag that matches `Cargo.toml` and both changelogs. The workflow builds and smoke-tests the macOS universal zip and the Windows and Linux preview packages, then publishes the GitHub release (RCs as prereleases). Homebrew (`wesleyel/tap/flowie`) follows the newest version, RCs included.
- **macOS signing**: with the `APPLE_DEVELOPER_ID_*` and `APPLE_NOTARY_*` repository secrets set, the app is Developer ID signed and notarized; without them it is ad-hoc signed.

## Docker image (`flowie-server`)

`.github/workflows/docker.yml` publishes `ghcr.io/wesleyel/flowie-server` for `linux/amd64` and `linux/arm64`:

- Pull requests: build and smoke-test only.
- Pushes to `main` that touch the server or its crates: the `main` tag.
- `vX.Y.Z`: `X.Y.Z`, `X.Y`, `X` and `latest`. `vX.Y.Z-rc.N`: only `X.Y.Z-rc.N`.

## Website and browser app (`flowie.org`)

The public website and bilingual documentation live in `wesleyel/flowie-site` and deploy on Cloudflare Pages at <https://flowie.org/> (browser preview at <https://flowie.org/app/>).

- `.github/workflows/pages.yml` builds `web/dist`, uploads `flowie-web-dist.tar.gz` to the rolling `web-preview` GitHub prerelease on `main`, deploys lightweight `wesleyel.github.io/flowie/*` → `https://flowie.org/*` redirects, and triggers `FLOWIE_SITE_DEPLOY_HOOK` (when configured) so Cloudflare Pages rebuilds `flowie.org`.
- `.github/workflows/release.yml` also triggers `FLOWIE_SITE_DEPLOY_HOOK` after publishing a desktop release so `/download/` and `/changelog/` refresh automatically.

## Crates.io libraries

Four workspace crates (`midrank`, `mathglyph`, `scrollmap`, `treeloom`) are dual-licensed (`MIT OR Apache-2.0`) and released independently to crates.io on their own SemVer cadence:

- **Maintainer CLI** (`scripts/release/crate-release.sh`):
  - `status`: show each crate's current version, latest `<crate>-v*` tag, and changed files since that tag.
  - `check [<crate>...]`: run full verification (`scripts/ci/check-crates.sh`).
  - `bump <crate> <version>`: update `crates/<crate>/Cargo.toml`, the single-line inline dependency in root `Cargo.toml`, `crates/<crate>/CHANGELOG.md`, and `Cargo.lock`.
  - `notes <crate> [<version>]`: extract release notes from `crates/<crate>/CHANGELOG.md`.
  - `tag <crate>`: verify a clean working tree and passing checks, create an annotated `<crate>-v<version>` tag, and print the `git push` command (never pushes automatically).
  - `publish <crate> [--dry-run]`: run `cargo publish --locked -p <crate> [--dry-run]` locally.
- **Tags**: standalone crate releases always use `<crate>-vX.Y.Z` (or `<crate>-vX.Y.Z-rc.N`) — never `v*`, which is reserved for Flowie desktop and Docker releases.
- **Workflow** (`.github/workflows/crates.yml`): triggers on `<crate>-v*` tag pushes or manually via `workflow_dispatch` (select a crate or `all`, optionally enabling `publish` for a single crate on `main`). It verifies the target crate(s) with `scripts/ci/check-crates.sh`, publishes to crates.io using `CRATES_IO_TOKEN` (or `CARGO_REGISTRY_TOKEN`) when set or GitHub OIDC Trusted Publishing (`rust-lang/crates-io-auth-action@v1`) otherwise, and creates a non-latest GitHub Release on tag pushes. Locally, `crate-release.sh publish` also picks up `CRATES_IO_TOKEN` from `.env` when `CARGO_REGISTRY_TOKEN` is unset.

## Mac App Store build (coming soon)

Built and uploaded by the maintainer with fastlane; see [`appstore/README.md`](../../appstore/README.md). `scripts/release/package-appstore.sh --local` makes an ad-hoc signed sandboxed build for local testing.

## iOS build & screenshots (coming soon)

```bash
scripts/screenshots/ios.py         # App Store screenshots (iPhone and iPad, English and Chinese), framed
scripts/release/package-ios.sh     # build/ios/appstore/Flowie-<version>-<build>.ipa
scripts/release/package-ios.sh --upload    # the same, then upload to TestFlight (needs a clean tree)
```

The version comes from `Cargo.toml` and the build number from the git commit count (or `FLOWIE_BUILD`). Signing and the App Store Connect key are covered in [`appstore/README.md`](../../appstore/README.md#ios-submission-checklist).
