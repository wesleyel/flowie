# Distribution Channels & Packaging Tools

Which channel and package format each platform should use, and why. Researched 2026-12-27; policies and prices change, so re-check the linked page before acting on a row. How releases are built today is in [releases.md](releases.md).

## Summary

| Platform | Today | Best target | Packaging tool | Main blocker |
|---|---|---|---|---|
| macOS | Notarized DMG per architecture, own Homebrew tap, Mac App Store | Keep all three | `cargo xtask package` (`hdiutil`, `codesign`, `notarytool`) | None |
| Windows | Unsigned per-user x64 installer and portable zip | winget, then signing or the Microsoft Store (MSIX) | Inno Setup; `makeappx` | Signing |
| Linux | x86_64 AppImage + tar.gz | Add arm64, then an install script | `appimagetool` (existing) | None |
| Linux, Flathub | None | Later, written by hand | `flatpak-builder` | Generative-AI policy, app ID |
| iPhone, iPad | App Store | Keep | Xcode, fastlane | None |
| Browser, server | `flowie.org/app/`, GHCR | Keep | Vite; Docker Buildx | None |

Keep `xtask` as the one packaging entry point and call each platform's native tool from it. No all-in-one packager is worth switching to:

| Tool | Decision | Reason |
|---|---|---|
| [Inno Setup](https://jrsoftware.org/isinfo.php) | Use | Per-user install without admin rights. [Zed](https://github.com/zed-industries/zed/blob/main/script/bundle-windows.ps1), also on GPUI, ships its Windows build this way |
| [Velopack](https://docs.velopack.io/getting-started/rust) | Skip | Needs the .NET SDK to pack and replaces the updater and manifests Flowie already has |
| [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) | Skip | Last release November 2025; covers less than `xtask` already does for signing and smoke tests |
| [cargo-dist](https://github.com/axodotdev/cargo-dist) | Skip | Active, but would take over the release workflow instead of adding the missing formats |
| [nFPM](https://nfpm.goreleaser.com/) | Only if `.deb` / `.rpm` are wanted | One config for both formats |

## Constraint: the in-app updater

`services/updater/desktop.rs` replaces the running executable in place. That works for the DMG, zip, AppImage and tar.gz, but not for files another package manager owns:

- **winget with the current zip**: winget tracks portable packages and refuses to remove one that was modified unless `--force` is passed, so an in-app update would break the next winget operation. Ship an installer instead of submitting the zip.
- **Microsoft Store, Flatpak, `.deb`, `.rpm`**: the install location isn't writable by the app. These builds must turn off self-update and point to their channel, as `UpdateKind::AppStore` does on the Mac.
- **Windows installer**: an installed copy (recognized by `unins000.exe` next to `Flowie.exe`) downloads the new installer and runs it after quitting, so the version listed in Windows Settings (and read by winget) stays right. A portable copy keeps replacing `Flowie.exe`.

## Windows

The installer (`assets/windows/flowie.iss`) sets up the Start menu entry, uninstaller and `.flowie` association. Neither it nor the zip is signed yet.

[Signing options](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) for an individual developer:

| Option | Cost | Notes |
|---|---|---|
| Microsoft Store, MSIX | Free | Microsoft signs the package; no SmartScreen warning; individual accounts are free |
| [SignPath Foundation](https://signpath.org/terms) | Free | Publisher shows as "SignPath Foundation". Requires an OSI license "without commercial dual-licensing", so **ask first whether the paid App Store edition disqualifies Flowie**. Each release needs manual approval |
| [Azure Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart) | About $10/month | Individuals must be in the US or Canada |
| OV certificate | $150–300/year | Key must live on a hardware token or cloud HSM |
| EV certificate | $400+/year | No longer skips SmartScreen, so not worth the premium |

Any certificate outside the Store still shows SmartScreen warnings until downloads build reputation.

Order of work:

1. Submit the installer to [winget](https://learn.microsoft.com/en-us/windows/package-manager/package/repository). The first manifest is submitted by hand; later ones can come from [winget-releaser](https://github.com/vedantmgoyal9/winget-releaser), which needs a classic token with `public_repo`.
2. Apply to SignPath, or publish an MSIX in the Store. The Store path also needs a self-update switch-off and a check of where packaged apps keep their data.
3. ARM64 build on the `windows-11-arm` runner.

## Linux

1. **arm64 AppImage and tar.gz**: GitHub offers an `ubuntu-22.04-arm` runner, so the glibc 2.35 baseline stays the same. The updater and site also need per-architecture assets: `linux_appimage` and `linux_tar_gz` in the update manifest don't name an architecture, so an arm64 build would currently be offered the x86_64 file.
2. **Install script** (`curl … | sh`) that unpacks the tar.gz into `~/.local`, as [Zed does](https://github.com/zed-industries/zed/blob/main/script/install.sh). In-app updates keep working because the files stay user-owned.
3. **Flathub**: the best-known Linux app store, but its [requirements](https://docs.flathub.org/docs/for-app-authors/requirements) currently mean:
   - The manifest must not contain AI-generated or AI-assisted content, and AI tools must not open the pull request or write its text. **Coding agents must not prepare this submission**; the maintainer has to write it.
   - AI-generated code in the app itself must be disclosed, and reviewers may reject on that basis.
   - `flowie.spokey.cn` isn't in reverse-DNS order. An ID such as `org.flowie.Flowie`, verified through `flowie.org`, is needed, and the ID can't be changed later without resubmitting.
4. **`.deb` / `.rpm`**: skip for now. Without a hosted package repository they don't update themselves.

## macOS

DMG, tap and App Store already cover the platform. The official `homebrew/cask` repository needs [225 stars, 90 forks or 90 watchers](https://docs.brew.sh/Package-Acceptance-Policy) for a self-submitted app; Flowie had 32 stars on 2026-12-27. Stay on the tap until then.

## Release page and website

- GitHub releases open with a badge table (`cargo xtask check-notes <version> --github`): one row per platform, brand-colored badges for the recommended package and gray for alternatives. Candidates leave out the App Store and browser rows, which only carry stable versions. The English and Chinese changelogs below it are collapsed by default.
- `flowie.org/download/` uses one platform × edition table and highlights the visitor's row. Its badges come from the release assets at build time.
- When adding a package format, update `render_downloads` in `xtask/src/notes.rs`, `RELEASE_SUFFIXES` in `xtask/src/checksum.rs`, the asset lists in `$FLOWIE_SITE_DIR/scripts/sync-upstream.mjs` and `sync-r2.mjs`, and `packagesOf` in `DownloadPage.astro`.
