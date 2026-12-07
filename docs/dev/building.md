# Building Flowie from Source

Flowie is Rust on [GPUI](https://gpui.rs) (through [gpui-kit](https://crates.io/crates/gpui-kit)), with [RaTeX](https://github.com/erweixin/RaTeX) for math. `rust-toolchain.toml` pins Rust (`1.98.1`); install it with [rustup](https://rustup.rs).

## Requirements

### macOS

macOS 13+ and the Xcode Command Line Tools (`xcode-select --install`). iCloud sync (`crates/flowie-cloudkit`) is compiled with `swiftc`; `FLOWIE_CLOUDKIT=0` skips it.

### Windows

Windows 10/11 x64 and Visual Studio Build Tools with **Desktop development with C++**.

### Linux

The release builds need glibc 2.35+. To build, install (Debian/Ubuntu names):

```bash
sudo apt install pkg-config libfontconfig-dev libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev
```

At run time Flowie needs a Vulkan driver, a CJK font such as Noto CJK for Chinese, Japanese and Korean, `xdg-desktop-portal` for file dialogs, and fcitx5 or IBus for input methods. It uses Wayland when available; `FLOWIE_X11=1` forces X11.

## Build and run

`cargo run -p flowie-app` runs a dev build on any desktop platform (`FLOWIE_DB=/tmp/x.sqlite` for a scratch outline). Release builds and packages:

```bash
cargo build --release -p flowie-app
scripts/release/bundle-macos.sh target/release/flowie Flowie flowie.spokey.cn   # macOS: build/Flowie.app (ad-hoc signed)
scripts/release/bundle-linux.sh target/release/flowie                           # Linux: tar.gz, plus AppImage if appimagetool is installed
```

On Windows, run `.\target\release\flowie.exe`.

### iOS (in development)

Needs Xcode, [Tuist](https://tuist.dev) and iOS 26+. Simulator builds need no signing:

```bash
scripts/apple/build-ios-ffi.sh    # rerun after changing Rust code
cd apple/FlowieApp && tuist generate --no-open
xcodebuild -workspace Flowie.xcworkspace -scheme Flowie \
    -destination 'platform=iOS Simulator,name=iPhone Air' -derivedDataPath ../../build/ios/DerivedData build
xcrun simctl install booted ../../build/ios/DerivedData/Build/Products/Debug-iphonesimulator/Flowie.app
xcrun simctl launch booted flowie.spokey.cn
```

### Browser (preview)

Needs Node 22+, the `wasm32-unknown-unknown` target and `llvm-tools`:

```bash
rustup target add wasm32-unknown-unknown && rustup component add llvm-tools
scripts/release/build-web.sh      # builds web/pkg, then the static site in web/dist
```

Serve `web/dist` from any HTTPS host (or `localhost`), or with `flowie-server serve --web web/dist`. `cd web && npm run dev` serves the sources and proxies `/v1/` to a local `flowie-server`.

## Repeated Wikipedia outline benchmark

On a desktop with Python 3 and [hyperfine](https://github.com/sharkdp/hyperfine) installed, pass two local UTF-8 Markdown files, Chinese first. The original files are linked in [Discussion #34](https://github.com/wesleyel/flowie/discussions/34).

```bash
python3 scripts/bench/wikipedia.py '/path/to/维基语料.md' '/path/to/英文维基语料.md'
```

For a reproducible public corpus, the optional fetcher reads complete articles from the pinned November 2023 [Wikimedia dataset](https://huggingface.co/datasets/wikimedia/wikipedia). It writes one outline per language with a Wikipedia root, one child per article and one bullet per nonempty source line, plus the source article URLs. The default is at least 100 MiB per language. Article and row counts vary with the text.

```bash
just bench-wiki
# or manually:
python3 scripts/bench/fetch.py wikipedia
python3 scripts/bench/wikipedia.py target/bench-data/public-wiki/wiki-zh.md target/bench-data/public-wiki/wiki-en.md
```

The runner builds the release benchmark and parses each document into a private SQLite fixture once. Each timed process loads that fixture into memory, draws the outline in a 1280 × 800 GPUI test window, collapses all levels and expands them again. It verifies the visible row counts after both commands. Each language gets two warmups and 20 measured runs by default (`--warmup`, `--runs`). The operating system's file cache stays warm. Edits are in memory, so the timings cover local layout and command processing without database writes or native compositor latency.

Each run creates a directory under `target/bench-data/results/`. `inputs.json` records the file sizes, SHA-256 hashes, node counts and revision. `wall-clock.json` contains hyperfine's full-process samples. `zh-phases.json` and `en-phases.json` contain the measured samples for opening through first draw and each fold command through its first draw, in milliseconds. The runner prints the median and nearest-rank P95 for each phase.

## Local checks

Dev builds don't embed the git commit (About shows `dev`), so committing never recompiles `flowie-app`; `--release` builds, or `FLOWIE_EMBED_GIT=1`, embed the short hash. Dev builds keep only line tables for debuginfo; set `CARGO_PROFILE_DEV_DEBUG=true` to step through code in lldb.

CI (`.github/workflows/ci.yml`) runs these on pull requests and pushes to `main`, plus `cargo deny check`. Locally, [`justfile`](../../justfile) wraps the common commands (`just --list`). CI runs the tests with [`cargo nextest run --workspace`](https://nexte.st), which runs the test binaries in parallel (`cargo test` checks the same tests):

```bash
cargo fmt --all -- --check
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --locked
RUSTFLAGS="-D warnings" cargo test --workspace --locked
scripts/ci/check-formats.sh
scripts/ci/check-crates.sh
scripts/release/release-notes.sh --check
cargo check --locked -p flowie-core -p flowie-sync -p midrank -p mathglyph -p scrollmap -p treeloom --no-default-features --target wasm32-unknown-unknown
scripts/ci/wasm-check.sh
scripts/release/build-web.sh
(cd web && npx playwright install chromium && npm run e2e)
```

`scripts/ci/check-crates.sh` validates the 4 standalone crates (`midrank`, `mathglyph`, `scrollmap`, `treeloom`): manifests, required files, package contents, clippy/tests/doctests for `--no-default-features` and `--all-features`, `wasm32-unknown-unknown`, docs.rs `cargo doc`, and `cargo package`. Pass `--quick` for manifest and package-list checks only (as in CI's `lint` job).

After a gpui-kit bump, `scripts/ci/check-gpui-patches.sh --check` diffs `third_party/gpui-pre-*` against upstream (see `FLOWIE-PATCH.md`).

Also useful: `cargo run -p mathglyph --features gpui --example math_demo` (math playground) and `cargo test -p flowie-ui -p flowie-app i18n -- --nocapture` (translation coverage).
