# Flowie `xtask`

Zero-proc-macro Rust automation CLI for Flowie's local checks, desktop packaging, standalone crate releases, and WebAssembly builds. Invoked via the `[alias]` (`xtask = "run --package xtask --locked --quiet --"`) in [`.cargo/config.toml`](../.cargo/config.toml):

```bash
cargo xtask <command> [options]
```

> When invoking from outside the repository root (such as `$FLOWIE_PRIVATE_DIR`), pass `--manifest-path "$FLOWIE_REPO/Cargo.toml"`: `cargo run --manifest-path "$FLOWIE_REPO/Cargo.toml" -p xtask --locked --quiet -- <command> ...`.

## Architecture

- [`src/lib.rs`](src/lib.rs): shared library core (`repo_root`, `workspace_version`, `SemVer`, `git_output` / `git_checked`, `TempDirGuard`, `command_exists`, `find_in_path`, `set_mode`) and public module exports.
- [`src/main.rs`](src/main.rs): `lexopt` CLI parsing and dispatch (no derive macros; `--flag=value` and non-UTF-8 paths just work).
- `src/smoke.rs`: MCP replies are parsed with `tinyjson`; `src/crates_release.rs`: manifests are read with `toml-span` (span-tracking, no serde) while version bumps edit the original bytes so comments and layout survive.
- Direct dependencies in [`Cargo.toml`](Cargo.toml): `anyhow`, `hex`, `sha2`, `lexopt`, `tinyjson`, `toml-span` — all proc-macro-free, so `cargo xtask` keeps its near-instant cold build.

---

## Commands

### `check-notes`

Validate or render bilingual release notes from [`CHANGELOG.md`](../CHANGELOG.md) and [`CHANGELOG.zh-CN.md`](../CHANGELOG.zh-CN.md).

```bash
cargo xtask check-notes --print-version           # Print [workspace.package].version from Cargo.toml
cargo xtask check-notes --check                   # Validate current version (or latest -rc.N) in both changelogs
cargo xtask check-notes <version> [--github]      # Print bilingual notes; --github adds the badge downloads table and folds each language
```

- **Environment**: `GITHUB_REPOSITORY` (defaults to `wesleyel/flowie` for `--github` download URLs).

### `check-formats`

Verify SQLite format snapshots (`crates/flowie-core/src/store/formats/v*.sql`), SemVer freeze rules, and reject row-replacing writes (`INSERT OR REPLACE` / `REPLACE INTO`).

```bash
cargo xtask check-formats               # CI mode: check against Cargo.toml and published v* tags
cargo xtask check-formats <version>     # Release mode: validate rules for tag X.Y.Z or X.Y.Z-rc.N
```

### `check-private-apis`

Verify that `Cargo.toml` wires `third_party/gpui_platform_macos` via `[patch.crates-io]` and that neither the patched sources nor (when `--binary` is given) a compiled binary reference stripped AppKit/CoreAnimation private APIs.

```bash
cargo xtask check-private-apis                           # Source & Cargo.toml guard
cargo xtask check-private-apis --binary <path>           # Also scan compiled binary bytes
```

### `smoke-mcp`

Smoke-test a compiled `flowie` executable over MCP stdio JSON-RPC (`initialize` + `ping`, 60 s timeout).

```bash
cargo xtask smoke-mcp <binary>
```

### `package`

Build, optionally smoke-test, and output a distributable desktop archive into `[outdir]` (defaults to `dist`).

```bash
cargo xtask package --platform <macos-arm64|macos-x64|windows-x64|linux-x64> [--smoke-test] <binary> [outdir]
```

- **macOS (`macos-arm64` / `macos-x64`)**: verifies Mach-O slice via `lipo`, wraps `Flowie.app` with `Info.plist` metadata + `plutil -lint`, signs/notarizes into `Flowie-<version>-macos-<arch>.dmg`, and with `--smoke-test` mounts the DMG, verifies `codesign`, runs `smoke-mcp`, launches with a temporary `FLOWIE_DB`, and tests `--background`.
- **Windows (`windows-x64`)**: stages `Flowie.exe` + `LICENSE`, archives `Flowie-<version>-windows-x64.zip` via `pwsh`/`powershell`, and (when Inno Setup 6 is installed) compiles [`assets/windows/flowie.iss`](../assets/windows/flowie.iss) into the per-user `Flowie-<version>-windows-x64-setup.exe`. `--smoke-test` requires the installer: it runs `smoke-mcp` on the extracted zip, then installs, updates over a running `mcp` helper and uninstalls.
- **Linux (`linux-x64`)**: validates desktop/MIME metadata when validators are present, packages `.tar.gz` and (when `appimagetool` + `patchelf` exist) `.AppImage` with bundled `xkbcommon` libs, and with `--smoke-test` verifies both archives plus `ldd` rpath resolution inside the extracted AppImage.
- **Environment**:
  - `FLOWIE_VERSION` (output filename version, defaults to `Cargo.toml` version)
  - `FLOWIE_MARKETING_VERSION`, `FLOWIE_BUILD_NUMBER` (macOS `Info.plist`)
  - macOS signing/notarization: `APPLE_DEVELOPER_ID_CERTIFICATE_P12`, `APPLE_DEVELOPER_ID_CERTIFICATE_PASSWORD`, `APPLE_NOTARY_KEY_ID`, `APPLE_NOTARY_ISSUER_ID`, `APPLE_NOTARY_API_KEY`, or local `APPLE_SIGN_IDENTITY` + `APPLE_NOTARY_PROFILE`
  - Windows: `ISCC` (path to `ISCC.exe` when it's not on `PATH` or in `Program Files (x86)\Inno Setup 6`)
  - Linux: `APPIMAGETOOL`, `ARCH`

### `bundle-macos`

Wrap a compiled macOS binary into a minimal ad-hoc signed `.app` bundle (used by `$FLOWIE_PRIVATE_DIR/scripts/package-appstore.sh` and local bundle builds). Prints the created `.app` path.

```bash
cargo xtask bundle-macos <binary> <app-name> <bundle-id> [outdir]
```

- **Environment**: `FLOWIE_VERSION` (overrides `CFBundleShortVersionString`).

### `sign-macos`

Sign and (when credentials are configured) notarize and staple an existing `.app` bundle into a `.dmg` or `.zip`.

```bash
cargo xtask sign-macos <app> <output>
```

### `bundle-linux`

Package a compiled Linux binary into `.tar.gz` and (when `appimagetool` is installed) `.AppImage`. Prints the generated artifact path(s).

```bash
cargo xtask bundle-linux <binary> [outdir]
```

- **Environment**: `FLOWIE_VERSION`, `ARCH`, `APPIMAGETOOL`.

### `checksum`

Verify all six desktop release packages (`macos-arm64.dmg`, `macos-x64.dmg`, `windows-x64-setup.exe`, `windows-x64.zip`, `linux-x86_64.tar.gz`, `linux-x86_64.AppImage`) for `<version>` inside `<dir>` and write `<dir>/SHA256SUMS.txt`.

```bash
cargo xtask checksum --version <version> <dir>
```

### `tap-update`

Extract `arm64` and `x64` `.dmg` SHA-256 digests from `<sums-file>` and update `Casks/<cask>.rb` (defaults to Stable `flowie`; RC is `flowie@rc`) in `$FLOWIE_TAP_REPO`. The Stable cask rejects RCs; neither cask may be downgraded by this command.

```bash
cargo xtask tap-update <version> <sums-file> [cask]
```

- **Environment**: `FLOWIE_TAP_REPO` (`owner/repo`), `GH_TOKEN` (`contents:write`).

### `crate`

Manage Flowie's five standalone `crates.io` crates (`midrank`, `mathglyph`, `outlinemd`, `scrollmap`, `treeloom`).

```bash
cargo xtask crate status                          # Version, latest <crate>-v* tag, and changed file count
cargo xtask crate check [--quick] [<crate>...]    # Metadata/package checks (--quick) or full matrix + wasm + doc + package
cargo xtask crate bump <crate> <version>          # Bump crate Cargo.toml, root workspace.dependencies, CHANGELOG.md, Cargo.lock
cargo xtask crate notes <crate> [<version>]       # Extract release notes section from crates/<crate>/CHANGELOG.md
cargo xtask crate version <crate>                 # Print crate version from crates/<crate>/Cargo.toml
cargo xtask crate tag <crate>                     # Verify clean tree & full checks, then create annotated <crate>-v<version> tag
cargo xtask crate publish <crate> [--dry-run]     # Publish via cargo publish --locked
```

- **Environment**: `CARGO_REGISTRY_TOKEN` or `CRATES_IO_TOKEN` (falls back to `CRATES_IO_TOKEN` in `.env` for local `publish`).

### `web`

Install pinned prebuilt WebAssembly tooling (`target/wasm-tools/`), test `flowie-wasm` under Node, and build the browser bundle (`web/pkg` + `web/dist`).

```bash
cargo xtask web tools [wasm-bindgen|wasm-opt|cargo-about]...   # Ensure prebuilt tools (defaults to wasm-bindgen)
cargo xtask web check                                          # Run flowie-wasm tests under Node
cargo xtask web build                                          # Compile flowie-app wasm, optimize, collect notices, and run Vite build
```

- **Environment**:
  - `FLOWIE_WEB_FAST=1` (skips thin-LTO and `wasm-opt -Os` for fast CI/dev builds)
  - `FLOWIE_REQUIRE_WASM_OPT` / `CI` (fail if `wasm-opt` is missing in non-fast builds)
  - `GITHUB_PATH` (appends downloaded tool `bin/` directories in GitHub Actions)

---

## Testing

```bash
cargo test -p xtask --locked
cargo clippy -p xtask --all-targets --locked -- -D warnings
```
