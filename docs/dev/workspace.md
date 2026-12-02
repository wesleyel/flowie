# Workspace Layout

Flowie is a Rust Cargo workspace paired with a Swift package (`apple/`) for iOS and macOS CloudKit, a GPUI Canvas browser shell (`web/`, Vite + OPFS worker over `flowie-app` compiled to wasm with `gpui_web`), and supporting build/release directories.

## Crates

| Crate | What it holds |
|---|---|
| `crates/flowie-core` | Model and persistence, **no UI**: `tree/` (`NodeId` UUIDs, `Node`, `Tree`, edit ops), `rank.rs` (fractional-index sibling keys: base-62 strings compared as bytes, never renumbered), `store/` (SQLite schema in `store/mod.rs`, `formats/v*.sql` snapshots, background `Writer` batching changes ~200 ms, Trash, imports, image metadata), `history.rs` (undo), `flatten.rs` (tree → visible `Row`/`DisplayRow`), `markup.rs` (inline formatting), `search.rs`, `journal.rs`, `hlc.rs`, `short_id.rs`, `io/` (text/Markdown/OPML), `package/` (`.flowie` share packages, three-way merge), `images.rs` (sha256 content-addressed `ImageDir`), `imports.rs`. Default features `store` (store, package, `ImageDir`) and `writer-thread` (`Writer`); without them it compiles for `wasm32-unknown-unknown`. |
| `crates/flowie-doc` | Document layer, **no GPUI**: `Workspace` owns the open outline's `tree`, `history`, `writer`, `imports`, `blobs`, `image_dir`, `prefs`, and `sync` (`SyncState`), opens the database, and runs the commit/undo/reentrant-transaction/tracking path (`Outcome`) every edit takes (`try_transaction`, `collect_unused_images`, `cursor`); also holds `api` (the `Outline` facade the native and browser apps share: page rows, edits with their `EditOutcome`, markup runs, search, backlinks, journal, Trash, with UTF-16 offsets), `SyncDriver`, `NativeSync`, `capture`, `find`, `keys`, and `utf16`. |
| `crates/flowie-sync` | Per-node sync, **no IO, no GPUI**, builds for wasm: `wire` (JSON `Envelope`/`NodeRecord`/`PrefsRecord`, golden vectors in `testdata/`), `merge` (field-by-field LWW by `flowie_core::hlc`), `engine` (`Engine`, `RecordStore`, `Backend`, `sync_once`), `memory`/`store` (in-memory backend and store for tests), and `http` (`HttpBackend`, behind the `http` feature). |
| `crates/flowie-editor` | Editing logic that needs no UI, **no GPUI**, builds for wasm: `state` (`Target`, `BlockSel`, `DropTarget`, `Inline`: page state that names bullets) and `reconcile` (keeps that state in line with the tree after undo/redo, sync, or an agent edit), and `heights` (`Fenwick` prefix sums, `HeightMap` with frozen/pending updates, `RowKey`, word-wrap line counting). Depends on `flowie-core` only. |
| `crates/flowie-server` | Self-hosted sync backend (binary `flowie-server`, see [Sync & Self-Hosting](../guide/sync.md)): axum + SQLite, stores envelopes without reading them, conditional saves (`seq`), long-polling change feed, sha256-named blob files, device tokens (`token add` / `list` / `revoke`); optionally serves the browser build (`web/dist`) with `--web`. |
| `crates/flowie-ffi` | Native bindings through UniFFI for Apple apps: a thin binding over `flowie_doc::api` (as remote types), plus the native-only self-hosted sync thread and the CloudKit engine calls. `scripts/ffi-swift-smoke.sh` builds Swift bindings and runs a smoke test. |
| `crates/flowie-cloudkit` | iCloud sync for macOS: `build.rs` compiles `apple/FlowieKit/Sources/FlowieCloudKit` and `swift/Bridge.swift` (C API) with `swiftc` into a static library linked into the GPUI binary; `CloudDriver` drives `CKSyncEngine` through `flowie-doc`'s `NativeSync`. Elsewhere, or with `FLOWIE_CLOUDKIT=0`, it builds without Swift and reports iCloud unavailable; only builds signed with Flowie's iCloud entitlements (Mac App Store / TestFlight) can sync. |
| `crates/flowie-wasm` | Browser core: `flowie_doc::api` and `flowie-sync` compiled to wasm with SQLite (`sqlite-wasm-rs` / OPFS), exposed through wasm-bindgen with JSON results. `scripts/wasm-check.sh` runs its tests under Node. |
| `crates/flowie-math` | KaTeX-compatible math layout via RaTeX, plus a GPUI painting element (`element.rs`). |
| `crates/flowie-ui` | The app's bottom layers, in a crate of their own so editing pages, services or the shell doesn't recompile them, and so they can't import those: `i18n` (`t!`, with `locales/` and `build.rs` embedding them), `platform` (desktop and browser glue), `command_schema`, `image`, `ui` (tokens and controls, with `assets/icons`), `text`, `components`, `config`. GPUI-based; depends on `flowie-core`, `flowie-doc` and `flowie-sync`. See [Module layering](#module-layering). |
| `crates/flowie-services` | The app's service layer, in a crate of its own for the same reason: `session` (`DocumentSession`: transactions, undo/redo, search/unread state; `session_images/` holds its per-target image access), `file_service/` (`FileService` in `mod.rs`: config persistence/watcher, startup image GC, import/export IO, workspace snapshot/reset; `native.rs` and `web.rs` hold the per-target halves), and `sync/` (`SyncRuntime`, with `desktop.rs` and `web.rs` drivers, iCloud through `flowie-cloudkit`). GPUI-based; builds on `flowie-ui`, `flowie-core`, `flowie-doc` and `flowie-sync`, and knows nothing of commands, pages or the shell. |
| `crates/flowie-app` | Desktop and browser (`gpui_web`) GPUI application on top of `flowie-ui` and `flowie-services` (binary `flowie`, plus `flowie mcp`, and `wasm32` `cdylib` target). |
| `third_party/gpui-pre-macos` | Excluded workspace crate patched via `[patch.crates-io]`: GPUI's macOS backend with private AppKit selectors removed for App Review (`FLOWIE-PATCH.md`). Keep the patch when bumping `gpui-kit`: `scripts/check-gpui-patches.sh [--check]` diffs both patched crates (`gpui-pre-web` too) against their pristine crates.io sources. |
| `third_party/gpui-pre-web` | Excluded workspace crate patched via `[patch.crates-io]`: GPUI's web backend (`FLOWIE-PATCH.md`). |

## Desktop and browser app (`crates/flowie-ui/src`, `crates/flowie-services/src` and `crates/flowie-app/src`)

`flowie-ui` holds the bullets marked *(flowie-ui)* below and `flowie-services` the one marked *(flowie-services)*; `flowie-app` re-exports their modules at its root (`pub use flowie_ui::{ui, components, …}`, `pub use flowie_services as services`), so app code keeps writing `crate::ui::…` and `crate::services::…`.

- `shell/`: application shell (`AppShell` in `app_shell/`: `mod.rs` struct, constructor and render, with `impl` blocks by concern in `events.rs`, `window_ops.rs`, `overlays.rs`, `files.rs`, `status.rs`, and `command_host.rs`), platform entry hosts (`desktop_host.rs`, `web_host.rs`), `PageHost` (`page_host.rs`) with cross-page navigation history, `OverlayStack` (`overlay_stack.rs`), in-window `menu_bar.rs`, and `WindowState` (`window/`: `mod.rs`, with `native.rs` placement and tray and a no-op `web.rs`).
- `pages/`: `Page` / `PageRoute` / `PageContext` (`mod.rs`) and full-page views: `node_page/` (`NodePage`, split by concern into `mod.rs`, `blocks`, `clipboard`, `display`, `editing`, `editor_view`, `footer`, `header`, `heights` (GPUI list glue over `flowie-editor`'s height map), `images`, `inline`, `navigation`, `popover`, `rows`, `selection`, `structure`), `settings/` (`mod.rs`, `general`, `appearance`, `editor`, `shortcuts`, `sync`, `agent/` (`native.rs`, `web.rs` stub), `about`), `trash.rs`, and `whats_new.rs` (reusing `NodePage` over an ephemeral `DocumentSession`).
- `services/` *(flowie-services)*: reactive `DocumentSession` (`session.rs`: transactions, undo/redo, search/unread state; `session_images/native.rs` and `web.rs` hold image access), async `FileService` (`file_service/`: `mod.rs` plus per-target `native.rs` and `web.rs`: config persistence/watcher, startup image GC, import/export IO, workspace snapshot/reset), and `sync/` (`SyncRuntime` in `mod.rs`, with `desktop.rs` and `web.rs` drivers).
- `commands/`: unified command registry, schema, built-ins, keymap/multi-key sequence engine, dispatcher, macro runner, and script seam (`mod.rs`, `schema.rs`, `builtin/` (`mod.rs` plus `meta`, `editing`, `formatting`, `outline`, `navigation`, `search`, `app`), `keymap.rs`, `dispatcher.rs`, `macro_runner.rs`, `script_seam.rs`).
- `config/` *(flowie-ui)*: typed reactive `AppConfig` and `ConfigStore` (`mod.rs`, migrating legacy `"keys"` maps into unified `bindings` rules).
- `platform/` *(flowie-ui)*: `PlatformHost` and `PlatformCapabilities` (`mod.rs`), desktop glue (`desktop/`: `mod.rs`, `tray.rs`, `window_frame.rs`, `window_place.rs`), and browser glue (`web/`: `mod.rs`, `images.rs`, `opfs.rs`).
- `components/` *(flowie-ui)*: reusable `RenderOnce` UI primitives and inputs (`banner`, `button`, `controls`, `field`, `list`, `menu`, `segmented`, `surface`, `text`, `text_field`, `toast`).
- `text/` *(flowie-ui)*: rich-text inline parsing/mapping, editor helpers, and selectable text (`editor`, `rich`, `selectable`).
- `ui/` *(flowie-ui)*: Flowie's visual tokens and low-level helpers (`theme`, `icons`, `scrollbar`, `anim`, `prompt`, `styled`).
- `overlays/`: floating overlays and modals (`palette`, `context_menu`, `format_menu`, `calendar`, `close_dialog`, `image_preview`).
- `share/`: `.flowie` package `export` and `import` modals.
- `agent/`: MCP stdio server (`mcp.rs`), local IPC socket (`ipc/`: shared claim and call logic in `mod.rs`, Unix sockets in `unix.rs`, Windows pipes in `windows.rs`), and request loop (`runtime.rs`); the outline operations it exposes run on `AppShell` in `shell/agent_tools.rs`. See [AI Assistants (MCP)](../guide/mcp.md).
- `dev/`: screenshot tooling (`shots.rs`), behind the `screenshots` feature (`scripts/screenshots.py`).
- `i18n.rs`, `image.rs`, `command_schema.rs` *(flowie-ui)*: localization (`t!(…)`, `locales/<code>.json`), image decoding/caching, and the command/binding data types.
- `tutorial.rs`, `lib.rs`, `main.rs`, `layering.rs`, `i18n_check.rs` and `store_keys.rs` (tests): built-in tutorial seeding, crate entry exports (`run_desktop` / `start_flowie`), CLI entry point (`flowie` GUI and `flowie mcp`), the layering guard, and the cross-crate checks that `t!` keys match `en.json` and that every `set_meta` / `set_pref` key is classified in `flowie-core`'s store.

### Module layering

Top-level modules form layers, listed here from the top down. A module may import (`crate::…`) only modules in its own row or in rows below it. The bottom layers are the `flowie-ui` and `flowie-services` crates, so Cargo enforces them: a `flowie-ui` module cannot name `services`, `pages` and the rest at all, and `services` cannot name `commands`, `pages` and the rest. Within `flowie-app`, `layering.rs` (a unit test) fails when an import points up; `shell` importing `dev` is the one exception (it wires in the screenshot tooling). Any row can become a crate of its own the same way.

| Layer | Modules | Crate |
|---|---|---|
| 8 | `dev` (screenshots feature) | `flowie-app` |
| 7 | `shell` (also hosts the agent's tool handlers in `agent_tools.rs`) | `flowie-app` |
| 6 | `share` | `flowie-app` |
| 5 | `pages`, `overlays` | `flowie-app` |
| 4 | `commands`, `agent`, `tutorial` | `flowie-app` |
| 3 | `services` | `flowie-services` |
| 2 | `components`, `config` | `flowie-ui` |
| 1 | `ui`, `text` | `flowie-ui` |
| 0 | `i18n`, `platform`, `command_schema`, `image` | `flowie-ui` |

Rules of thumb: pure shared data (`command_schema`'s `BindingTarget`/`KeybindingRule`, `config`'s `AgentMode`/`ThemeMode`) sits at or below its lowest user; a low layer that must call up takes a callback or plain data (`Theme::build` takes the resolved dark override and accent, `agent::start` takes a request handler) rather than importing the higher type. Test code and comments are exempt.

### Platform seams

Per-target code lives behind one `#[cfg]` at module level, not inline: a parent module declares `#[cfg(...)] #[path = "native.rs"] mod host;` and `#[cfg(...)] #[path = "web.rs"] mod host;` (`unix.rs`/`windows.rs` for the IPC socket) and calls the same free functions or types in both. Examples: `file_service/`, `session_images/`, `shell/window/`, `pages/settings/agent/`, `agent/ipc/`, `services/sync/`, and the `PlatformHost`/`PlatformCapabilities` seam in `flowie-ui`'s `platform/`. When adding platform behavior, extend the matching pair (same signatures in both files) so a change for one target cannot silently skip another.

### Data flow

Edits run in `NodePage` (or MCP tool handlers / browser listeners) through `DocumentSession` (`transact` / `commit_structure` / `commit_typing`), mutate `ws.tree`, and commit through `Workspace` (recording `History`, queuing writes on `Writer`, and marking sync state). `DocumentSession` emits `SessionEvent`s (`TreeChanged`, `HistoryApplied`, etc.), which refresh `NodePage` (`flatten` and Fenwick height tables), wake `SyncRuntime`, and trigger GPUI re-renders.

## Non-Rust directories

- `apple/`:
  - `apple/FlowieKit`: Swift package (`Package.swift`) wrapping generated `FlowieFFI` bindings: `FlowieCloudKit` (`CKSyncEngine` over a host protocol, shared with the Mac via `flowie-cloudkit`), `FlowieUI` (the iOS SwiftUI/UIKit layer, which also builds on macOS) and `FlowieInbox` (the share extension's inbox of shares for the app to import; no Rust). `scripts/apple-package-check.sh` builds and runs `cloudkit-check` and `ui-check` with the plain Swift toolchain.
  - `apple/FlowieApp`: iOS app (Tuist `Project.swift`, plus `Control` Control Center extension and `Share` share extension) over `FlowieUI` and `build/ios/FlowieFFI.xcframework` (`scripts/build-ios-ffi.sh`, `scripts/package-ios.sh`; see [Building from Source](building.md)).
- `web/`: browser preview, running `flowie-app` 1:1 on an HTML `<canvas>` via `gpui_web` (`web/pkg`), hosted by a thin TypeScript/Vite shell (`web/src/main.ts`, `web/src/storage-worker.ts` persisting SQLite `memvfs` and images to OPFS, and `web/src/pwa.ts`), with Playwright end-to-end tests in `web/e2e/`. `scripts/build-web.sh` builds the wasm and then `web/dist` (hashed assets, plus `sw.js` generated from `web/sw.js` with the list of built files), deployed to GitHub Pages (`/flowie/app/`), any HTTPS static host, or `flowie-server serve --web web/dist`; `npm run dev` in `web/` serves the sources and proxies `/v1/` to a local `flowie-server`.
- `scripts/`: build, packaging, CI verification, icon, screenshot, and setup scripts (including `setup-wiki.sh`, `check-formats.sh`, `release-notes.sh`).
- `appstore/`: Mac App Store and iOS App Store release config: fastlane metadata, screenshots, privacy manifest, and sandbox build files.
- `website/`: Flowie's Jekyll GitHub Pages site (home, downloads, privacy policy, terms, `llms.txt`).
- `docs/`: user and developer documentation (`README.md`, `guide/`, `dev/`).
- `wiki/`: local clone of the roadmap wiki (`wesleyel/flowie.wiki.git`), excluded from main git via `.git/info/exclude` and pointed to by `.to` (see [Roadmap Wiki](wiki.md)).
