# gpui_platform_macos 0.3.0, patched for the Mac App Store

This is [gpui_platform_macos 0.3.0](https://crates.io/crates/gpui_platform_macos/0.3.0) from crates.io
(Apache-2.0, see `LICENSE-APACHE`), wired into the workspace via `[patch.crates-io]` in `Cargo.toml`
so all builds use the same App Store-clean macOS platform backend.

## Why

Mac App Store Review (Guideline 2.5.1) rejects binaries that reference non-public Apple APIs.
Upstream `gpui_platform_macos 0.3.0` registers and calls several private AppKit/CoreAnimation
selectors and class names unconditionally in `src/window.rs`. Flowie removes only those private
API references with the smallest possible diff while keeping public GPUI APIs (`WindowParams`
including `app_owns_titlebar_drag`) compiling cleanly.

## Patch hunks (`src/window.rs`)

1. **`_opaqueRectForWindowMoveWhenInTitlebar` (lines ~266, ~667, ~989, ~1180, ~3958)**:
   - Do not register `sel!(_opaqueRectForWindowMoveWhenInTitlebar)` on `GPUIView`, drop
     `opaque_rect_for_window_move_when_in_titlebar`, and drop `MacWindowState::app_owns_titlebar_drag`.
   - Keep `WindowParams { app_owns_titlebar_drag: _, .. }` as a compiling no-op. Any titlebar
     click-delay / drag-threshold handling in Flowie must use public AppKit/GPUI APIs.
2. **`_windowRestorationOptions` (lines ~300, ~335)**:
   - Do not register `sel!(_windowRestorationOptions)` on `GPUIWindowStateKeyedUnarchiver` and
     drop `window_state_unarchiver_restoration_options` (and its `NSWindowRestorationOptions`
     lookup). On macOS 15+, windows may reopen on the current Space instead of their original Space.
3. **`_zoomFill:` (line ~2399)**:
   - Replace `respondsToSelector: sel!(_zoomFill:)` / `msg_send![window, _zoomFill: ...]` in the
     `"Fill"` titlebar double-click branch with the public `msg_send![window, zoom: ...]`.
4. **Diagonal resize cursors (line ~2802)**:
   - Replace `NSCursor._windowResizeNorthWestSouthEastCursor` and
     `NSCursor._windowResizeNorthEastSouthWestCursor` for `ResizeUpLeftDownRight` /
     `ResizeUpRightDownLeft` with public `NSCursor.arrowCursor`.
5. **`CAChameleonLayer` (line ~4250)**:
   - Remove the `className == "CAChameleonLayer"` desktop-tinting hide check in
     `remove_layer_background` (Flowie does not use `WindowBackgroundAppearance::Blurred`).

## Changed files

Checked against the pristine crate by `scripts/ci/check-gpui-patches.sh --check`; keep this list in sync.

- `src/window.rs`

## How to re-apply on upgrade

1. Fetch the new upstream `gpui_platform_macos` release (`cargo fetch`) and copy `Cargo.toml`,
   `LICENSE-APACHE`, and `src/` from `$CARGO_HOME/registry/src/*/gpui_platform_macos-<version>/`
   into `third_party/gpui_platform_macos/`.
2. Re-apply the 5 hunks in `src/window.rs` (or check whether upstream removed any of them),
   ensuring `cargo clippy -p gpui_platform_macos --locked -- -D warnings` is clean.
3. Audit the new upstream `gpui_platform_macos` (and other macOS `gpui*` crates in `Cargo.lock`)
   for any newly introduced leading-underscore selectors or private frameworks.
4. Update the version and hunk notes in this file, then run:
   - `bash scripts/ci/check-gpui-patches.sh --check`
   - `cargo xtask check-private-apis`
   - Build a release macOS `flowie` binary and verify with `cargo xtask check-private-apis --binary <path>`
     (and `strings` / `nm -u`).
