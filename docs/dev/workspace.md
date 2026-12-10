# Workspace Layout

A Rust Cargo workspace, plus Swift for Apple platforms (`apple/`) and a thin TypeScript shell for the browser (`web/`).

## Crates

| Crate | Role |
|---|---|
| `flowie-core` | Model and persistence, no UI: tree and edit ops (using `midrank` for sibling ordering and `outlinemd` for Markdown/plain-text/OPML import and export), SQLite store (`store/`, `formats/v*.sql`), undo, search, journal, `.flowie` packages, images. Builds for wasm without its default features. |
| `flowie-doc` | Document layer, no GPUI: `Workspace` (the open outline and its commit/undo path) and `api`, the facade shared by desktop, browser and iOS. |
| `flowie-sync` | Sync engine, no IO: built on `treeloom` for HLC, movable-tree CRDT topology, and field-by-field merge; adds the Flowie wire format, `Engine`, and HTTP backend. |
| `flowie-editor` | Editing logic with no GPUI, builds for wasm: `PageModel` (what an outline page shows: zoom, search filter, rows and leaving rows, block selection) with its row index and splice rules, page state that names bullets, reconciling it after undo, sync or agent edits, and the row height map (backed by `scrollmap`). |
| `flowie-server` | Self-hosted sync server (axum + SQLite); can also serve `web/dist`. |
| `flowie-ffi` | UniFFI bindings for the Apple apps. |
| `flowie-cloudkit` | iCloud sync on macOS (Swift built by `build.rs`); see [iCloud Sync Internals](icloud.md). |
| `flowie-wasm` | The first browser client's core; the app no longer uses it, but CI still runs its tests (`scripts/ci/wasm-check.sh`). |
| `midrank` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): concurrent-safe base-62 fractional indexing keys with ASCII byte-order sorting. |
| `mathglyph` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): vector KaTeX math layout (RaTeX) and optional native GPUI element (`gpui` feature). |
| `outlinemd` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): lossless Markdown, indented plain-text, and OPML 2.0 outline parser and serializer. |
| `scrollmap` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): Fenwick variable-height virtual list map and optional GPUI overlay scrollbar (`gpui` feature). |
| `treeloom` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): IO-free hybrid logical clocks, movable-tree CRDT topology, and field-level LWW sync engine. |
| `flowie-ui` | The app's bottom layers (GPUI): `i18n` (`t!`, `locales/`), `platform`, `command_schema`, `image`, `ui`, `text`, `components`, `config`. A crate of its own so editing the layers above doesn't recompile it, and so it can't import them. |
| `flowie-services` | The app's service layer (GPUI): `DocumentSession`, `FileService` and the sync runtime. Builds on `flowie-ui` and knows nothing of commands, pages or the shell. |
| `flowie-commands` | Layer 4 (GPUI): command registry and dispatcher, `ACTIONS` metadata, keymap, macro runner, and the tutorial outline. Builds on `flowie-ui` and `flowie-services`; knows nothing of pages or the shell. |
| `flowie-agent` | The agent interface: local IPC socket, `flowie mcp` stdio bridge and request runtime (desktop only). The host passes its default database and screenshot-session probe to `mcp::configure`. |
| `flowie-outline` | Layer 3 (GPUI): the outline page `NodePage` (`node_page/`), the `Page` contract (`PageEvent`, `PageRoute`, shared row metrics), page history, and the pages built directly on it (`whats_new`, `trash`). Builds on `flowie-commands`, `flowie-services` and `flowie-ui`; knows nothing of the shell, overlays or Settings. |
| `flowie-settings` | Layer 4 (GPUI): the Settings page (`SettingsPage`, one tab per area). |
| `flowie-overlays` | Layer 4 (GPUI): floating overlays and modals: palette, Quick Capture, context and format menus, calendar, templates, image preview, update and close dialogs. |
| `flowie-share` | Layer 4 (GPUI): `.flowie` share-package import and export dialogs. |
| `flowie-lint` | Static checks (i18n keys, crate layering, store keys) that read files rather than run the app, so `cargo nextest run -p flowie-lint` skips building `flowie-app`. |
| `flowie-app` | The binary: the app shell (`shell/`: `AppShell`, desktop and web hosts, page host, menu bar), the opt-in `debug_api`, and startup. Everything else comes from the crates above, named directly. |
| `third_party/gpui-pre-*` | Patched GPUI backends (macOS without private APIs, for the App Store; web). Keep the patches when bumping `gpui-kit`; `scripts/ci/check-gpui-patches.sh --check` diffs them against their crates.io sources. |

## Desktop crates

`flowie-app` names the crates below directly (`flowie_ui::ui::…`, `flowie_commands::…`, `flowie_outline::node_page::…`); it re-exports none of them.

- `shell/` *(flowie-app)*: app shell, desktop and web hosts, page navigation, overlay stack, menu bar.
- `node_page/`, `whats_new`, `trash` *(flowie-outline)*: the outline page, the `Page` contract, and the pages built on it.
- `SettingsPage` *(flowie-settings)*; `palette`, `quick_capture`, … *(flowie-overlays)*; package dialogs *(flowie-share)*.
- `services/` *(flowie-services)*: `DocumentSession` (transactions, undo), file IO, sync runtime.
- `commands/`, `tutorial` *(flowie-commands)*: command execution primitives (`CommandRegistry`), static user action metadata (`ActionId` / `ACTIONS`), and keymap, menu, `/` slash, and palette projections.
- `agent/` *(flowie-agent)*: the MCP server (<https://flowie.org/guide/mcp/>); its outline operations run on `AppShell` in `shell/agent_tools.rs`.
- `debug_api/` *(flowie-app)*: headless & live GPUI offscreen screenshot, keystroke simulation, and frame-pacing debug API (opt-in `debug-api` feature; omitted from default, Web, and release builds).
- `config/`, `platform/`, `components/`, `text/`, `ui/`, `i18n.rs`, `image.rs`, `command_schema.rs`, `build_info.rs` *(flowie-ui)*: settings, platform glue, UI building blocks, translations. Themes, fonts and sizes are described in [UI Framework](ui-framework.md).

An edit goes through `DocumentSession` into `Workspace`, which records undo, queues the database write and marks sync state; the page then re-renders.

### Crate layering

A crate may depend only on crates of a lower layer, and crates on one layer never depend on each other; the `crates_only_depend_downwards` test in `flowie-lint` reads the manifests and fails on any other edge. Editing a layer therefore never rebuilds the ones below it, and each layer's tests build without the ones above (`cargo nextest run -p flowie-outline` needs no shell). `shell` importing `debug_api` under `debug-api` stays inside `flowie-app`.

| Layer | Crates | What |
|---|---|---|
| 5 | `flowie-app` | `shell`, `debug_api`, startup |
| 4 | `flowie-settings`, `flowie-overlays`, `flowie-share` | Settings page, overlays and modals, share dialogs |
| 3 | `flowie-outline` | `NodePage`, the `Page` contract, What's New, Trash |
| 2 | `flowie-commands` | commands, keymap, tutorial |
| 1 | `flowie-services`, `flowie-agent` | `DocumentSession`, file and sync services; agent IPC and MCP |
| 0 | `flowie-ui` | `i18n`, `platform`, `command_schema`, `image`, `ui`, `text`, `components`, `config`, `build_info` |

A low layer that must call up takes a callback or plain data rather than importing the higher type.

### Platform seams

Per-target code sits behind one `#[cfg]` at module level: the parent declares `#[path = "native.rs"]` and `#[path = "web.rs"]` (or `unix.rs`/`windows.rs`) versions of the same module, with the same signatures in both, as in `file_service/`, `session_images/`, `shell/window/`, `flowie-settings/src/agent/`, `flowie-agent/src/ipc/` and `services/sync/`. Extend both files together so a change for one target can't silently skip the other.

## Other directories

- `apple/`: `FlowieKit` (Swift package: CloudKit, iOS UI, share inbox), `FlowieApp` (the iOS app, built with Tuist), and `PrivacyInfo.xcprivacy`.
- `web/`: Vite shell that runs `flowie-app` on a `<canvas>` via `gpui_web`, with an OPFS storage worker, a PWA service worker and Playwright tests.
- `scripts/`: build, packaging, benchmark, icon and check scripts (`ci/`, `release/`, `apple/`, `bench/`, `assets/`).
- `wiki/`: local clone of the todo wiki, never committed ([Todo Wiki](wiki.md)).
- External companion repositories (referenced via environment variables in `.env` — see `.env.example`):
  - `$FLOWIE_SITE_DIR`: Astro + Starlight website and bilingual documentation at <https://flowie.org>.
  - `$FLOWIE_PRIVATE_DIR`: private App Store metadata, store screenshot framing, and `fastlane` release tooling.
