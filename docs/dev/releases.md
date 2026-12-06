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

## Website and browser app

`.github/workflows/pages.yml` builds `website/` and `web/` on pull requests and deploys them from `main` to <https://wesleyel.github.io/flowie/> and <https://wesleyel.github.io/flowie/app/>.

## Mac App Store build (coming soon)

Built and uploaded by the maintainer with fastlane; see [`appstore/README.md`](../../appstore/README.md). `scripts/release/package-appstore.sh --local` makes an ad-hoc signed sandboxed build for local testing.

## iOS build & screenshots (coming soon)

```bash
scripts/screenshots/ios.py         # App Store screenshots (iPhone and iPad, English and Chinese), framed
scripts/release/package-ios.sh     # build/ios/appstore/Flowie-<version>-<build>.ipa
scripts/release/package-ios.sh --upload    # the same, then upload to TestFlight (needs a clean tree)
```

The version comes from `Cargo.toml` and the build number from the git commit count (or `FLOWIE_BUILD`). Signing and the App Store Connect key are covered in [`appstore/README.md`](../../appstore/README.md#ios-submission-checklist).
