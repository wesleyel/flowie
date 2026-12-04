# Flowie Documentation

Documentation is organized into **User Guides** (using Flowie, syncing, and MCP) and **Developer Guides** (workspace architecture, building from source, releases, and contributing).

## User Guides

| Guide | Covers |
|---|---|
| [Using Flowie](guide/usage.md) | Tutorial, keyboard shortcuts, inline markup, search syntax, import/export, Trash, and where local data lives |
| [Sync & Self-Hosting](guide/sync.md) | Self-hosted sync with Docker (`ghcr.io/wesleyel/flowie-server`) or `flowie-server`, the browser preview and its storage, and iCloud |
| [AI Assistants (MCP)](guide/mcp.md) | Built-in MCP server setup, available tools, undo behavior, and tool stability guarantees |

## Developer & Maintainer Guides

| Guide | Covers |
|---|---|
| [Workspace Layout](dev/workspace.md) | Rust crates, desktop app modules, Apple (`apple/`) and browser (`web/`) layers, and data flow |
| [Cross-platform UI](dev/cross-platform-ui.md) | Proposal (in Chinese): per-form-factor interfaces over one codebase, touch design, App Store risks |
| [UI Framework](dev/ui-framework.md) | Design tokens, themes and theme files, fonts and sizes, and how components use them |
| [Building from Source](dev/building.md) | Platform toolchains, building and running macOS / Windows / Linux / iOS / Web, and local CI checks |
| [Releases & Packaging](dev/releases.md) | Desktop releases (`release.yml`), Docker GHCR publishing (`docker.yml`), GitHub Pages, and App Store packaging |
| [iCloud Sync Internals](dev/icloud.md) | CloudKit container, record types, image files, and deploying schema changes |
| [Versioning & Compatibility](dev/versioning.md) | SemVer rules, SQLite format migrations and backups, share packages, sync wire protocol, and MCP compatibility |
| [Translating Flowie](dev/translations.md) | Desktop JSON locales, iOS string catalogs, and translation checks |
| [Todo Wiki](dev/wiki.md) | The maintainer's todo list: local `wiki/` clone (`scripts/setup-wiki.sh`) and the `to` task CLI |
