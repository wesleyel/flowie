# Workspace Layout

A Rust Cargo workspace, plus Swift for Apple platforms (`apple/`) and a thin TypeScript shell for the browser (`web/`).

## Crates

| Crate | Role |
|---|---|
| `flowie-core` | Model and persistence, no UI: tree and edit ops, SQLite store (`store/`, `formats/v*.sql`), undo, search, journal, import/export, `.flowie` packages, images. Builds for wasm without its default features. |
| `flowie-doc` | Document layer, no GPUI: `Workspace` (the open outline and its commit/undo path) and `api`, the facade shared by desktop, browser and iOS. |
| `flowie-sync` | Sync engine, no IO: wire format, field-by-field merge, `Engine`, HTTP backend. |
| `flowie-server` | Self-hosted sync server (axum + SQLite); can also serve `web/dist`. |
| `flowie-ffi` | UniFFI bindings for the Apple apps. |
| `flowie-cloudkit` | iCloud sync on macOS (Swift built by `build.rs`); see [iCloud Sync Internals](icloud.md). |
| `flowie-wasm` | The first browser client's core; the app no longer uses it, but CI still runs its tests (`scripts/wasm-check.sh`). |
| `flowie-math` | KaTeX-compatible math layout (RaTeX) and its GPUI element. |
| `flowie-app` | The GPUI app for desktop and browser (binary `flowie`, also `flowie mcp`). |
| `third_party/gpui-pre-*` | Patched GPUI backends (macOS without private APIs, for the App Store; web). Keep the patches when bumping `gpui-kit`. |

## `flowie-app/src`

- `shell/`: app shell, desktop and web hosts, page navigation, overlays, menu bar.
- `pages/`: the outline page (`node_page/`), Settings, Trash, What's New.
- `services/`: `DocumentSession` (transactions, undo), file IO, sync runtime.
- `commands/`: command registry and keymap.
- `agent/`: the MCP server ([AI Assistants](../guide/mcp.md)).
- `config/`, `platform/`, `components/`, `text/`, `ui/`, `overlays/`, `share/`: settings, platform glue, UI building blocks, `.flowie` import/export.

An edit goes through `DocumentSession` into `Workspace`, which records undo, queues the database write and marks sync state; the page then re-renders.

## Other directories

- `apple/`: `FlowieKit` (Swift package: CloudKit, iOS UI, share inbox) and `FlowieApp` (the iOS app, built with Tuist).
- `web/`: Vite shell that runs `flowie-app` on a `<canvas>` via `gpui_web`, with an OPFS storage worker, a PWA service worker and Playwright tests.
- `scripts/`: build, packaging and check scripts.
- `appstore/`: App Store metadata and packaging config.
- `website/`: the GitHub Pages site.
- `wiki/`: local clone of the roadmap wiki, never committed ([Roadmap Wiki](wiki.md)).
