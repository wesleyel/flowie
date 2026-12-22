# Flowie on Rune

A separate client on the same Flowie document model. Desktop, WebAssembly and the mobile hosts use the same Rust view, input handling and undo journal. The existing GPUI executable, Apple project and web client remain available. The workspace pins [anomalyco/rune](https://github.com/anomalyco/rune/tree/221df8e8f2e0a0200bbbcff02c6df4b1031e3846) in Cargo.lock.

## Desktop

Use a native build host and run commands from the repository root. The Windows build uses Rust 1.100.0 with the MSVC C++ tools and a Windows SDK. The application embeds its icon and reads the original SVG sources at build time.

```sh
cargo run --locked -p flowie-rune --bin flowie-rune-desktop
cargo build --locked --release -p flowie-rune --bin flowie-rune-desktop
cargo test --locked -p flowie-rune -p flowie-doc -p flowie-core -p flowie-sync --tests
cargo fmt -p flowie-rune -- --check
cargo clippy --locked -p flowie-rune --all-targets -- -D warnings
```

The desktop database defaults to `Flowie Rune/flowie.sqlite` under the system's local data directory. Set `FLOWIE_RUNE_DB` to an absolute, separate path for development. The old client's `FLOWIE_DB` setting does not redirect this client. Keep the database, its images and per-device `.rune.json` together for backups. Close all clients before copying. A lock prevents a second Rune writer from silently overwriting the same notebook.

A new notebook opens an editable introduction in Chinese or English. Set `FLOWIE_LANG=zh-CN` or `FLOWIE_LANG=en` before the first launch to override detection. Language, theme, accent, size and spacing are also available under Appearance.

To open a stored item in the current notebook, pass `flowie://node/<UUID>?expand=keep` to the desktop executable at launch. The `all` and `none` values temporarily expand or fold the branch for that visit. The original `flowie:<UUID>` links also work. Opening links from other apps depends on the host's URL handling. Running this executable does not register a system-wide handler or redirect an existing GPUI installation.

## Working with an outline

| Action | Windows and Linux |
| --- | --- |
| New page / new item | Ctrl + Shift + N / Ctrl + N |
| Split an item / new line in the item | Enter / Shift + Enter |
| Indent / outdent | Tab / Shift + Tab |
| Move a branch | Alt + Up or Down, or drag its dot |
| Complete an item / edit a note | Ctrl + Enter / Ctrl + Shift + Enter |
| Zoom in / go to the parent | Ctrl + ] / Ctrl + [ |
| Keep the first one, two or three levels / expand all | Alt + 1, 2 or 3 / Alt + 0 |
| Find within this page / search the notebook | Ctrl + F / Ctrl + K |
| Commands / keyboard reference | Ctrl + Shift + K / Ctrl + / |

Use Command for Ctrl shortcuts on Apple platforms. The numeric level bindings are available on non-Apple hosts. In the header search, type to preview results with their ancestors, Enter to keep a filter and Escape to return to the previous caret. Filters accept predicates such as `is:todo`, `has:note` and tags. Click the filter to refine it.

Type `/` for formats or `[[` to link another item. Typing a space after `##`, `[]`, `[x]`, `1.` or `>` at the beginning of an item changes its kind. Paste a Markdown list into an empty item to create branches in a single undo step. The [sample outline](examples/river.md) uses the ordinary importer. It is never added automatically to a personal notebook.

The side panel has independent folds. Drag an item onto a page there to move a branch across pages. On a small screen, tap a row to change the top bar to editing tools. Long-press a dot to select rows. On the narrowest screens long-press the completion button to change the item kind. Touch scrolling stays available in the drawer.

## Web

Install the Rust target, the matching wasm-bindgen CLI and a Clang/LLVM toolchain with WebAssembly support. The build script needs Python 3.10+ and access to the Rune checkout Cargo resolved. From the repository root, with the default target directory, run

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cargo build --release --locked --lib -p flowie-rune --target wasm32-unknown-unknown
python3 crates/flowie-rune/web/build.py --wasm target/wasm32-unknown-unknown/release/flowie_rune.wasm --out target/rune-site
python3 crates/flowie-rune/web/serve.py target/rune-site --open
node --test crates/flowie-rune/web/storage.test.mjs crates/flowie-rune/web/sync.test.mjs
```

Use the same browser profile and origin, by default `http://127.0.0.1:41736/`. The loader takes a Web Lock, opens the IndexedDB snapshot and then starts Rune. User settings and a recovery copy use browser storage. The desktop notebook is separate. Use the file menu to export before clearing site data, leaving a temporary profile or changing the host or port. Local serving is sufficient and there is no npm step.

## Native packages and data exchange

See [macOS and Linux](desktop/README.md) and [Android and iOS](mobile/README.md) for build prerequisites, test signing and packaging. Package scripts have their own tests.

```sh
python3 -m unittest discover -s crates/flowie-rune/desktop
python3 -m unittest discover -s crates/flowie-rune/mobile
```

Use Markdown, OPML or text to transfer outlines between clients. Imports append to the current page. Choose **Insert images** to add PNG or JPEG files. Use a Flowie package to carry the outline and its images together. The browser stores pictures in the same IndexedDB database as the notebook.

Choose **Server sync** to connect the whole notebook to a Flowie server. Changes, deletions and images sync both ways. Use an HTTPS server you trust or a loopback endpoint for local development. A cross-origin server must allow the web app to send authenticated requests. The device token stays in memory. Closing the dialog leaves sync running. Stop sync in the dialog, quit the app, or refresh or close the browser tab to end the session. Reconnect on each launch.

## Reproducing the interface

The normal release executable omits developer capture controls. For snapshots use a debug build or opt into the `capture` feature on an optimized build. Capture commands load an in-memory outline.

```sh
cargo run --locked -p flowie-rune -- --snap river.png --scene river --size 1260x860 --scale 1.5 --settle
cargo run --locked --release -p flowie-rune --features capture -- --snap dusk.png --scene river-night --size 1260x860 --scale 1.5 --settle
```

The desktop tests drive Rune's runtime with pointer, keyboard, composition, selection, search, scroll, gesture and safe-area events. They also check undo boundaries, mirror identity, database locking and failures while saving. These complement native launch and physical-device checks.
