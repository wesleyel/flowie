# Building Flowie from Source

Flowie is written in Rust on [GPUI](https://gpui.rs), Zed's GPU UI framework, taken through [gpui-kit](https://crates.io/crates/gpui-kit)'s snapshots of Zed's GPUI, with [RaTeX](https://github.com/erweixin/RaTeX) for KaTeX-compatible math. Its controls (`crates/flowie-ui/src/ui`) are its own, drawn in the macOS style.

For user data locations, see [Using Flowie](../guide/usage.md#where-data-lives). For CI, packaging, Docker GHCR publishing, and App Store workflows, see [Releases & Packaging](releases.md).

## Requirements

### macOS

- macOS 13 or later
- Xcode Command Line Tools (`xcode-select --install`); full Xcode isn't needed
- Rust via [rustup](https://rustup.rs); `rust-toolchain.toml` picks the version (`1.98.1`)

GPUI compiles its Metal shaders when the app starts, so no Metal compiler is needed at build time. iCloud sync (`crates/flowie-cloudkit`) is Swift, compiled with the Command Line Tools' `swiftc`; `FLOWIE_CLOUDKIT=0` builds without it. Only the Mac App Store package, signed with the iCloud entitlements, can use it (see [Sync & Self-Hosting](../guide/sync.md#icloud-app-store-editions-coming-soon)). `third_party/gpui-pre-macos` is GPUI's macOS backend with its private AppKit calls removed, for the App Store; see `FLOWIE-PATCH.md` there.

### Windows

- The prebuilt Windows x64 package is a preview.
- Windows 10 or 11 (64-bit)
- Visual Studio Build Tools with the **Desktop development with C++** workload (MSVC + Windows SDK)
- Rust via [rustup](https://rustup.rs) (`x86_64-pc-windows-msvc`)

### Linux

Released as a preview: an AppImage and a tar.gz for x86_64, built on Ubuntu 22.04, so they need glibc 2.35 or later. To build it yourself, besides Rust via rustup, GPUI's X11 and Wayland backends need these development packages (Debian/Ubuntu names):

```bash
sudo apt install pkg-config libfontconfig-dev libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev
```

At run time Flowie needs:

- **A Vulkan driver** (Mesa's is fine).
- **fontconfig and fonts.** The interface font and `monospace` are whatever fontconfig picks. Chinese, Japanese and Korean text needs a CJK font such as Noto CJK (`fonts-noto-cjk` on Debian/Ubuntu, `google-noto-sans-cjk-fonts` on Fedora, `noto-fonts-cjk` on Arch).
- **xdg-desktop-portal** with a backend, for the open and save dialogs (Import, Export, Insert Image). GNOME and KDE come with one; on i3, sway and other bare window managers install `xdg-desktop-portal` and `xdg-desktop-portal-gtk`. Without it Flowie says it can't open the file dialog.
- **An input method**, for typing Chinese and other languages: fcitx5 or IBus reach Flowie through Wayland's `text-input-v3` or, on X11, XIM (with `XMODIFIERS=@im=fcitx` or `@im=ibus` set as usual). Input methods are among what the preview still needs reports on.

Flowie runs on Wayland when the session has it, else on X11. It asks the window manager for a title bar; GNOME doesn't draw one for Wayland apps, so there Flowie draws its own in the menu bar, with the window buttons from GNOME's layout. `FLOWIE_X11=1` runs Flowie on X11 instead (XWayland under a Wayland session), where the window manager always draws the title bar, but text can look blurry with fractional scaling.

## Build and run

### macOS

```bash
cargo build --release -p flowie-app
scripts/bundle-macos.sh target/release/flowie Flowie flowie.spokey.cn
open build/Flowie.app
```

`bundle-macos.sh` wraps the binary in an ad-hoc signed `.app` for your own Mac; the version comes from the workspace `Cargo.toml`. Copy it to `/Applications` if you like.

During development, `cargo run -p flowie-app` starts it without building a bundle.

### Windows

```powershell
cargo build --release -p flowie-app
.\target\release\flowie.exe
```

Release builds embed `assets/AppIcon.ico` and use the Windows GUI subsystem (no console window), while still supporting `flowie.exe mcp` over piped stdio.

### Linux

```bash
cargo build --release -p flowie-app
./target/release/flowie
```

To package it the way releases are:

```bash
scripts/bundle-linux.sh target/release/flowie
```

This makes `build/Flowie-<version>-linux-<arch>.tar.gz` and, with [appimagetool](https://github.com/AppImage/appimagetool) on `PATH` (or in `APPIMAGETOOL`), `build/Flowie-<version>-linux-<arch>.AppImage`, which also needs `patchelf`: the AppImage carries `libxkbcommon`, `libxkbcommon-x11` and `libxcb-xkb`, which light X11 desktops may lack. Smaller icon sizes need ImageMagick. The tar.gz is an install prefix: extract it into `~/.local` and refresh the desktop's caches so the menu entry, icon and `.flowie` file type show up (`~/.local/bin` must be on `PATH`, since the menu entry runs `flowie`):

```bash
tar -xzf build/Flowie-*-linux-*.tar.gz -C ~/.local --strip-components=1
update-desktop-database ~/.local/share/applications
update-mime-database ~/.local/share/mime
```

Both name the desktop entry, icon and window `flowie.spokey.cn`, so Wayland matches the window to its icon.

### iOS (in development)

The iOS app (`apple/FlowieApp`) is FlowieUI's SwiftUI views over the Rust core through `flowie-ffi`. It needs Xcode and [Tuist](https://tuist.dev). Simulator builds need no signing:

```bash
scripts/build-ios-ffi.sh                  # build/ios/FlowieFFI.xcframework + Swift bindings
cd apple/FlowieApp && tuist generate --no-open
xcodebuild -workspace Flowie.xcworkspace -scheme Flowie \
    -destination 'platform=iOS Simulator,name=iPhone Air' -derivedDataPath ../../build/ios/DerivedData build
xcrun simctl install booted ../../build/ios/DerivedData/Build/Products/Debug-iphonesimulator/Flowie.app
xcrun simctl launch booted flowie.spokey.cn
```

Run `scripts/build-ios-ffi.sh` again after changing Rust code. The app needs iOS 26 or later. The outline is kept in the App Group container (`group.flowie.spokey.cn`), in `Library/Application Support/Flowie/flowie.sqlite` (`xcrun simctl get_app_container booted flowie.spokey.cn groups` shows where); one left in the app's own Application Support by an earlier build moves there on launch. To check the launch rule (back to the last page within the hour, otherwise today's journal), a debug build takes another time: `xcrun simctl launch booted flowie.spokey.cn -FlowieNow 2026-11-28T09:00:00+08:00`.

`Project.swift` signs automatically with team `5D26F33GNM` (the app `flowie.spokey.cn`, its Control Center extension `flowie.spokey.cn.JournalControl` and its share extension `flowie.spokey.cn.Share`, which shares the App Group with the app). The share extension never opens the outline: it leaves each share as a JSON file in the group container's `inbox/`, which the app adds to the journal when it starts or comes back (`FlowieInbox`); to try the import without the share sheet, put a file there by hand. Debug builds use CloudKit's Development environment and the development push service, Release builds (TestFlight, the App Store) Production. To check a Release build in the Simulator, which leaves out the self-hosted sync settings, add `-configuration Release` to the `xcodebuild` line above; the app is then in `Release-iphonesimulator`. The app icon comes from `swift scripts/make-icon.swift --ios apple/FlowieApp/Resources/Assets.xcassets/AppIcon.appiconset`.

### Browser (preview)

Requires Node 22+, the `wasm32-unknown-unknown` target, and `rustup`'s `llvm-tools` component (`llvm-ar` archives SQLite's C objects for WebAssembly):

```bash
rustup target add wasm32-unknown-unknown && rustup component add llvm-tools
scripts/build-web.sh
```

This compiles `flowie-app` (`--target wasm32-unknown-unknown`) into `web/pkg`, generates third-party notices (`cargo-about` when installed, plus `web/scripts/notices.mjs` for npm packages), type-checks `web/`, and bundles the app, OPFS storage worker, WebAssembly binary and service worker (`sw.js`) into `web/dist` with relative asset URLs (`base: "./"`).

`web/dist` is a plain static bundle:
- Deploy it to **any HTTPS static host** at the root or any subpath (GitHub Pages publishes it at <https://wesleyel.github.io/flowie/app/> via `.github/workflows/pages.yml`). HTTPS (or `localhost`) is required for OPFS and service workers; no `Cross-Origin-Opener-Policy` / `Cross-Origin-Embedder-Policy` headers are needed because Flowie runs `gpui_web` single-threaded with `memvfs` synced to OPFS.
- Or serve it alongside the sync API with `flowie-server serve --web web/dist` (see [Sync & Self-Hosting](../guide/sync.md#in-a-browser-preview)).

During frontend development, `cd web && npm run dev` serves the sources with Vite and proxies `/v1/` to `FLOWIE_SERVER` (default `http://127.0.0.1:8787`).

### One instance per outline

Launching Flowie again while it is open brings the open window forward instead of opening the outline twice; a launch with `--background` (as `flowie mcp` starts it) just exits. The running app owns a local socket per database (a Unix socket in `/tmp` on macOS, in `$XDG_RUNTIME_DIR` or `/run/user/<uid>` on Linux, or a named pipe on Windows), which is also what `flowie mcp` talks to.

## Local checks

Dev builds don't embed the git commit (About shows `dev`), so committing never recompiles `flowie-app`; `--release` builds, or `FLOWIE_EMBED_GIT=1`, embed the short hash.

CI (`.github/workflows/ci.yml`) checks pull requests and pushes to `main` across macOS, Windows, and Linux. It checks both changelogs, checks SQLite format snapshots, runs the `flowie-wasm` Node test suite (`scripts/wasm-check.sh`), builds the browser version (`scripts/build-web.sh`), runs the Playwright end-to-end suite (`npm run e2e`), and runs `cargo deny check`.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/check-formats.sh
scripts/release-notes.sh --check
# after a gpui-kit bump: diff third_party/gpui-pre-* against upstream, check FLOWIE-PATCH.md
scripts/check-gpui-patches.sh --check
# flowie-core's model, without its default `store` and `writer-thread` features, builds for the browser
rustup target add wasm32-unknown-unknown
cargo check -p flowie-core --no-default-features --target wasm32-unknown-unknown
# the browser version: wasm tests under Node, build into web/dist, and Chromium end-to-end tests
rustup target add wasm32-unknown-unknown && rustup component add llvm-tools
scripts/wasm-check.sh
scripts/build-web.sh
(cd web && npx playwright install chromium && npm run e2e)   # FLOWIE_E2E_ALL=1 adds Firefox and WebKit
```

CI runs the tests with [`cargo nextest run --workspace`](https://nexte.st), which runs the test binaries in parallel (`cargo test --workspace` checks the same tests).

Dev builds keep only line tables for debuginfo, enough for backtraces; set `CARGO_PROFILE_DEV_DEBUG=true` to step through code in lldb.

`npm run check` and `npm run build` in `web/` type-check and bundle against an existing `web/pkg`.

Handy extras:

```bash
cargo run -p flowie-math --example math_demo      # formula rendering playground
cargo test -p flowie-ui -p flowie-app i18n -- --nocapture       # translation coverage report
```
