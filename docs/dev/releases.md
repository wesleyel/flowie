# Releases & Packaging

## Desktop releases and Homebrew

- **Test packages**: manually run **Desktop Packages** (`.github/workflows/release.yml`) against a branch or tag. Download the seven-day workflow artifacts. This does not publish a release.
- **Releases**: push a `vX.Y.Z` or `vX.Y.Z-rc.N` tag matching the workspace version in `Cargo.toml` and both changelogs (`CHANGELOG.md` and `CHANGELOG.zh-CN.md`). The package jobs build and smoke-test the macOS universal zip and the Windows x64 and Linux x86_64 preview packages. When all succeed, the workflow uploads the archives and SHA-256 files to a draft, then publishes it. A rerun does not overwrite an already published version. RCs are GitHub prereleases; Homebrew (`wesleyel/tap/flowie`) follows the newest published version, including RCs.
  - **Optional macOS notarization**: if `APPLE_DEVELOPER_ID_CERTIFICATE_P12` (base64 `.p12`), `APPLE_DEVELOPER_ID_CERTIFICATE_PASSWORD`, `APPLE_NOTARY_KEY_ID`, `APPLE_NOTARY_ISSUER_ID`, and `APPLE_NOTARY_API_KEY` (`.p8` PEM contents) are set as repository secrets, `release.yml` signs `Flowie.app` with Developer ID + hardened runtime, notarizes it via `xcrun notarytool`, and staples the ticket before zipping; otherwise it falls back to ad-hoc signing.

## Docker image (`flowie-server`)

The self-hosted sync server (`crates/flowie-server`) is published to GitHub Container Registry at **`ghcr.io/wesleyel/flowie-server`** via `.github/workflows/docker.yml`:

- **Platforms**: multi-architecture `linux/amd64` and `linux/arm64` manifests built natively and merged via `docker buildx imagetools create`.
- **Pull requests**: builds the `linux/amd64` image and runs `flowie-server --help` as a smoke test without pushing.
- **Pushes to `main`** (affecting `Dockerfile`, `Cargo.toml`, `Cargo.lock`, `crates/flowie-server/**`, `crates/flowie-sync/**`, `crates/flowie-core/**`, or the workflow): publishes the `main` tag.
- **Version tags (`v*`)**:
  - Release candidate tags (`vX.Y.Z-rc.N`) publish `:X.Y.Z-rc.N` without updating `:latest` or major/minor tags.
  - Stable tags (`vX.Y.Z`) publish `:X.Y.Z`, `:X.Y`, `:X`, and `:latest`.

## Website and hosted browser app

Changes under `website/` or `web/` (and its Rust crates) are built and link-checked on pull requests and deployed to GitHub Pages from `main` (<https://wesleyel.github.io/flowie/> and <https://wesleyel.github.io/flowie/app/>) by `.github/workflows/pages.yml`. The public [downloads page](https://wesleyel.github.io/flowie/download.html) lists desktop releases and Docker self-hosting instructions.

## Mac App Store build (coming soon)

The App Store package is built and uploaded by the maintainer with fastlane; it needs the maintainer's signing certificates. See [`appstore/README.md`](../../appstore/README.md).
`scripts/package-appstore.sh --local` makes the same sandboxed app, ad-hoc signed, for testing the sandbox on your own Mac.

## iOS build & screenshots (coming soon)

### App Store screenshots

The App Store screenshots (iPhone 6.9" in portrait and iPad 13" in landscape, English and Simplified Chinese) come from one command:

```bash
scripts/ios-screenshots.py
scripts/ios-screenshots.py --device iphone --locale zh-Hans --only 03 search --no-build
```

It builds the Debug app for the Simulator, writes a demo outline per language (`cargo run -p flowie-ffi --example demo_outline`, where the demo text is), and takes each shot with a fresh copy of it, light appearance and a 9:41 status bar. Each device and language has a Simulator of its own (`Flowie Screenshots iPhone en-US` and so on, made on first use, set to that language), and they run at once (`--jobs N` for fewer); an unchanged build isn't reinstalled. `simctl` can't turn a Simulator, so the `ScreenshotTests` UI-test target (only that) turns the iPad to landscape. Launch arguments open each state: the launch rule's keys for the page, and, in debug builds, `-FlowieSearch <query>` and `-FlowieCapture <text>` (`ScreenshotArguments.swift`). Captures go to `appstore/fastlane/ios/screenshots-source/<locale>/`. Home also supplies the website's device images. The same command frames the captures with localized headlines in `appstore/fastlane/ios/screenshots/<locale>/`. To change just the artwork, run `scripts/ios-screenshots.py --frame-only` on macOS. The `fastlane ios screenshots` lane uploads the framed PNGs. See [iOS submission checklist](../../appstore/README.md#ios-submission-checklist).

### Packaging and TestFlight upload

```bash
scripts/package-ios.sh             # build/ios/appstore/Flowie-<version>-<build>.ipa
scripts/package-ios.sh --upload    # the same, then upload it to App Store Connect (TestFlight)
```

It builds the Rust core, archives the Release configuration with the desktop's version (from `Cargo.toml`) and build number (the git commit count, or `FLOWIE_BUILD`), exports an App Store `.ipa` and checks it (production push and iCloud, versions of the app and the extensions, the App Group, privacy manifest, icon). Signing is automatic: with the App Store Connect API key in `appstore/fastlane/.env` (see `appstore/README.md`), `xcodebuild` makes the profiles itself; otherwise it uses the account signed in to Xcode. `--upload` needs a clean working tree.
