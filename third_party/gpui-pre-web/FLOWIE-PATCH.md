# gpui-pre-web 0.3.14, patched for browser IME input, candidate placement, emulated HiDPI, and macOS Option shortcuts

This is [gpui-pre-web 0.3.14](https://crates.io/crates/gpui-pre-web/0.3.14) from crates.io
(Apache-2.0, see `LICENSE-APACHE`), Zed's `gpui_web` crate as published for gpui-kit 0.11.0.
It is used through `[patch.crates-io]` in the workspace `Cargo.toml`.

The changes, each marked `Flowie patch`, fix three browser IME and HiDPI bugs and one shortcut bug:

1. **Duplicate first character & key hijacking during IME composition (`src/events.rs`, `src/window.rs`)**:
   - In `register_key_down` / `register_key_up`, check `this.is_composing.get() || event.is_composing() || event.key_code() == 229` (`VK_PROCESSKEY`) *before* dispatching `KeyDown` or falling back to `replace_text_in_range`, and return without calling `event.prevent_default()`. On macOS Chrome/Safari/Firefox, the initial keystroke before `compositionstart` arrives with `event.key` set to the Latin letter and `event.is_composing()` still `false`, while `keyCode == 229`; previously `gpui_web` inserted that character before composition began (producing e.g. `ttest`).
   - Track `saw_composition_update` so single-step `compositionstart` → `compositionend` commits without a `compositionupdate` still commit `data`.

2. **IME candidate window stuck at `(0, 0)` (`src/ime_mirror.rs`, `src/window.rs`)**:
   - Implement `PlatformWindow::update_ime_position`, schedule a coalesced `ime_candidate_bounds()` sync whenever `set_input_handler` updates, and update synchronously on `compositionstart` so the hidden `<textarea>` tracks the active caret / composition rect relative to the `<canvas>`.
   - Style the hidden `<textarea>` with `white-space: nowrap`, `wrap="off"`, `pointer-events: none`, and zero padding/border/margin so a `1px`-wide element does not soft-wrap context onto hundreds of lines, and align `scrollLeft`/`scrollTop` for edge carets.

3. **Emulated HiDPI / DevTools DPR viewport halving (`src/window.rs`)**:
   - In `create_resize_observer_closure`, cross-check `devicePixelContentBoxSize / dpr` against `entry.content_rect()` (`rect.width()`, `rect.height()`). Under CDP / Chrome DevTools device emulation (and Playwright `deviceScaleFactor: 2`), `devicePixelContentBoxSize` can report unscaled physical pixels while `window.devicePixelRatio` is overridden, halving GPUI's logical viewport and offsetting DOM pointer coordinates; fall back to `contentRect` multiplied by `dpr` when they diverge by more than 2 CSS pixels.

4. **macOS Option shortcuts never match (`src/events.rs`)**:
   - macOS browsers put the character Option composes into `event.key` (`⌥1` → `¡`, `⌥R` → `®`, `⌥E` → `Dead`), so `alt-*` and `cmd-alt-*` bindings on digits and letters never fired. `keystroke_key` takes the base key from the physical `event.code` (`Digit1`, `KeyR`) when Option (without Control) is held on macOS and `event.key` is not already a letter or digit, matching native GPUI; `key_char` still carries the composed character, which is typed when no binding claims the keystroke.

## Changed files

Checked against the pristine crate by `scripts/ci/check-gpui-patches.sh --check`; keep this list in sync.

- `src/events.rs`
- `src/ime_mirror.rs`
- `src/window.rs`

Reapply when upgrading gpui-kit, or drop this copy once upstream includes equivalent fixes.

To see exactly what differs from upstream (and verify the list above), run
`scripts/ci/check-gpui-patches.sh [--check]` from the repository root.
