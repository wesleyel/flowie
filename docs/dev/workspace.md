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
| `flowie-wasm` | The first browser client's core; the app no longer uses it, but CI still runs its tests (`cargo xtask web check`). |
| `midrank` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): concurrent-safe base-62 fractional indexing keys with ASCII byte-order sorting. |
| `mathglyph` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): vector KaTeX math layout (RaTeX) and optional native GPUI element (`gpui` feature). |
| `outlinemd` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): lossless Markdown, indented plain-text, and OPML 2.0 outline parser and serializer. The Outline MD wire format — Markdown with trailing `[…]` tag blocks and `mode: patch` documents — is [SPEC.md](../../crates/outlinemd/SPEC.md), with its conformance cases in `crates/outlinemd/spec_test/`. |
| `scrollmap` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): Fenwick variable-height virtual list map and optional GPUI overlay scrollbar (`gpui` feature). |
| `treeloom` | Standalone crate (`0.1.0`, `MIT OR Apache-2.0`, published to crates.io): IO-free hybrid logical clocks, movable-tree CRDT topology, and field-level LWW sync engine. |
| `flowie-ui` | The app's bottom GPUI layer: `i18n` (`t!`, `locales/`), `platform`, `command_schema` (schemas, `SettingsTabId`, `CommandState`, `OverlayRequest`, `PaletteRequest`, `FormatMenuAllowsFormatting`), `image`, `ui` (including `probe`), `text`, `components`, `config`, `build_info` (`commit`, `running_version`, `compare_semver`). |
| `flowie-app` | The desktop app crate (`flowie` binary, browser wasm `cdylib` exports, and static `tests/` for `i18n_check`, `store_keys`, `layering`): internal layered modules (`services`, `agent`, `actions` -> `page` -> `commands`, `outline`, `settings`, `share` -> `overlays` -> `shell`, `debug_hooks`). |
| `flowie-debug` | Standalone debug & screenshot binary (`flowie-debug`, `shot`, `bench-ui`, `--headless`, `shot.*` IPC, `flowie_debug_*` MCP tools) powered by `gpui/test-support`. Plugs into `flowie-app` at startup via `flowie_app::debug_hooks`, keeping `gpui/test-support` and `image` out of the shipped `flowie` binary. |
| `third_party/gpui-pre-*` | Patched GPUI backends (macOS without private APIs, for the App Store; web). Keep the patches when bumping `gpui-kit`; `scripts/ci/check-gpui-patches.sh --check` diffs them against their crates.io sources. |

## Desktop crates & module layering

Desktop code sits across 4 crates (`flowie-editor`, `flowie-ui`, `flowie-app`, `flowie-debug`), and `flowie-app/src/` keeps internal modules strictly layered:

- `flowie-editor`: GPUI-free editing and `PageModel` logic (builds for wasm).
- `flowie-ui`: `config/`, `platform/`, `components/`, `text/`, `ui/`, `i18n.rs`, `image.rs`, `command_schema.rs`, `build_info.rs`. Themes, fonts and sizes are described in [UI Framework](ui-framework.md).
- `flowie-app`:
  - `services/`: `DocumentSession` (transactions, undo), file IO, sync runtime, updater.
  - `agent/`: the MCP server (<https://flowie.org/guide/mcp/>); its outline operations run on `AppShell` in `shell/agent_tools.rs`.
  - `actions/`: static user action metadata (`ActionId` / `ACTIONS`), structured icons, target builders, and `KeymapEngine`.
  - `page/`: the `Page` / `PageSlot` trait, `PageEvent`, `PageRoute`, `PageViewState`, `PageScroll`, `ZoomOrigin`, and shared layout helpers.
  - `commands/`, `tutorial/`: command execution primitives (`CommandRegistry`), macro runner, dispatcher, command palette catalog, native menu builder, and tutorial generator.
  - `outline/`: `NodePage` (`node_page/`), `history`, `whats_new`, `trash` (implements `page::Page`).
  - `settings/`: `SettingsPage` (implements `page::Page`; knows nothing of `outline` or `commands`).
  - `share/`: `.flowie` share-package import and export dialogs (knows nothing of `outline`).
  - `overlays/`: floating modals, menus, Quick Capture, command/jump palette.
  - `shell/` + `debug_hooks.rs`: `AppShell`, `PageHost`, `OutlineSidebar`, `OverlayStack`, menu bar, desktop and web hosts, and the runtime `DebugHooks` table.
- `flowie-debug`: standalone debug binary (`src/main.rs` installs `flowie_debug::install()` and calls `flowie_app::shell::desktop_host::run_desktop()`), omitted from release, Web, and App Store builds.

An edit goes through `DocumentSession` into `Workspace`, which records undo, queues the database write and marks sync state; the page then re-renders.

### Crate & module layering

A crate or module may depend only on layers below it, and siblings on the same layer never depend on each other; `crates/flowie-app/tests/layering.rs` checks both crate manifests (`crates_only_depend_downwards`) and internal `crate::<mod>` imports (`app_modules_only_depend_downwards`).

| Layer | Scope | What |
|---|---|---|
| Crate 2 | `flowie-debug` | standalone debug binary (`gpui/test-support`, `image`) |
| Crate 1 | `flowie-app` | `flowie` binary, wasm `cdylib`, layered app modules, `tests/{i18n_check,store_keys,layering}` |
| Crate 0 | `flowie-ui` | GPUI UI base (`i18n`, `platform`, `command_schema`, `ui`, `text`, `components`, `config`, `build_info`) |
| — | `flowie-editor` | GPUI-free editing & `PageModel` (no `gpui`, `flowie-ui`, `flowie-app`, `flowie-debug`) |

Inside `flowie-app/src/`:

| Module Layer | Modules |
|---|---|
| 4 | `shell`, `debug_hooks` |
| 3 | `overlays` |
| 2 | `commands`, `outline`, `settings`, `share` |
| 1 | `page` |
| 0 | `services`, `agent`, `actions` |

A low layer that must call up takes a callback or plain data rather than importing the higher type.

### Platform seams

Per-target code sits behind one `#[cfg]` at module level: the parent declares `#[path = "native.rs"]` and `#[path = "web.rs"]` (or `unix.rs`/`windows.rs`) versions of the same module, with the same signatures in both, as in `services/file_service/`, `services/session_images/`, `shell/window/`, `settings/agent/`, `agent/ipc/` and `services/sync/`. Extend both files together so a change for one target can't silently skip the other.

## Other directories

- `apple/`: `FlowieKit` (Swift package: CloudKit, iOS UI, share inbox), `FlowieApp` (the iOS app, built with Tuist), and `PrivacyInfo.xcprivacy`.
- `web/`: Vite shell that runs `flowie-app` on a `<canvas>` via `gpui_web`, with an OPFS storage worker, a PWA service worker and Playwright tests.
- `scripts/`: build, packaging, benchmark, icon and check scripts (`ci/`, `release/`, `apple/`, `bench/`, `assets/`).
- `xtask/`: zero-proc-macro Cargo automation CLI (`cargo xtask`) for release note/SQLite format checks, MCP smoke tests, cross-platform desktop packaging, `SHA256SUMS.txt` generation, Homebrew cask updates, standalone crate releases, and web/wasm toolchains.
- `wiki/`: local clone of the todo wiki, never committed ([Todo Wiki](wiki.md)).
- External companion repositories (referenced via environment variables in `.env` — see `.env.example`):
  - `$FLOWIE_SITE_DIR`: Astro + Starlight website and bilingual documentation at <https://flowie.org>.
  - `$FLOWIE_PRIVATE_DIR`: private App Store metadata, store screenshot framing, and `fastlane` release tooling.
