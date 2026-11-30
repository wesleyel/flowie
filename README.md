<p align="center">
  <img src="assets/icon.png" width="128" alt="Flowie icon">
</p>

<h1 align="center">Flowie</h1>

<p align="center">
  A fast, keyboard-first outliner for thinking in lists — local-first, native Rust, and under your control.
</p>

<p align="center">
  <a href="https://wesleyel.github.io/flowie/"><img src="https://img.shields.io/badge/website-flowie-3557e6" alt="Website"></a>
  <a href="https://wesleyel.github.io/flowie/app/"><img src="https://img.shields.io/badge/web%20app-try%20now-0EA5E9" alt="Browser Preview"></a>
  <a href="docs/README.md"><img src="https://img.shields.io/badge/docs-guide%20%26%20dev-0b7285" alt="Documentation"></a>
  <a href="https://github.com/wesleyel/flowie/actions/workflows/ci.yml"><img src="https://github.com/wesleyel/flowie/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/wesleyel/flowie/pkgs/container/flowie-server"><img src="https://img.shields.io/badge/ghcr.io-flowie--server-2496ED?logo=docker&logoColor=white" alt="Docker Image on GHCR"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue" alt="License: GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux%20%7C%20Web-lightgrey" alt="macOS, Windows, Linux, and Web">
</p>

<p align="center">
  <b>English</b> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="https://wesleyel.github.io/flowie/">Website</a> ·
  <a href="https://wesleyel.github.io/flowie/app/">Browser Preview</a> ·
  <a href="https://wesleyel.github.io/flowie/download.html">Downloads</a> ·
  <a href="docs/README.md">Docs</a> ·
  <a href="https://github.com/wesleyel/flowie/discussions">Discussions</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

---

Flowie brings nested outlining, bidirectional links, live LaTeX math, fast search, and AI tool access into one GPU-accelerated workspace. Zoom into any bullet as its own page, mirror ideas across branches, and keep everything in a local SQLite database on your own device.

It requires no account, no hosted cloud, and no tracking — and when you want multi-device sync, you can self-host `flowie-server` with a single Docker container.

<p align="center">
  <img src="assets/demo.gif" width="820" alt="Flowie demo: slash commands, live LaTeX math, zoom in/out, and quick open">
</p>

## Why Flowie

| | What it means |
|---|---|
| **Local-first storage** | Outlines, images, and history live in a local SQLite database (or OPFS in the browser) with no account or tracking. |
| **Native GPU speed** | Written in Rust on [GPUI](https://gpui.rs); only visible rows are drawn, keeping 10,000+ bullet outlines smooth. |
| **Connected thinking** | Every bullet is a page; link with `[[` and backlinks, mirror bullets across locations, and keep daily journals. |
| **Math and rich blocks** | Inline `$…$` and display `$$…$$` LaTeX rendered natively as you type, plus headings, to-dos, code blocks, and images. |
| **Self-hosted sync** | Sync devices through your own `flowie-server` via [Docker (GHCR)](https://github.com/wesleyel/flowie/pkgs/container/flowie-server), with field-by-field offline merging. |
| **Keyboard and AI ready** | Every action has a customizable shortcut (including mouse side buttons) and a built-in [MCP](https://modelcontextprotocol.io) server. |

## Start here

| I want to… | Start with |
|---|---|
| Try in the browser | Open the [Browser Preview](https://wesleyel.github.io/flowie/app/) — runs locally in OPFS, works offline as a PWA. |
| Install the desktop app | Get [macOS, Windows, or Linux builds](https://wesleyel.github.io/flowie/download.html) from GitHub Releases or Homebrew. |
| Self-host sync with Docker | Pull `ghcr.io/wesleyel/flowie-server` and follow the [Sync & Self-Hosting guide](docs/guide/sync.md). |
| Learn shortcuts and syntax | Read [Using Flowie](docs/guide/usage.md) for keybindings, markup, search filters, and import/export. |
| Connect an AI assistant | Follow the [MCP setup guide](docs/guide/mcp.md) to expose your outline to Claude or other MCP clients. |
| Build or contribute | Read [Building from Source](docs/dev/building.md), [Workspace Layout](docs/dev/workspace.md), and [`CONTRIBUTING.md`](CONTRIBUTING.md). |

### Quick install & run

- **macOS (Homebrew)**:

```bash
brew install --cask wesleyel/tap/flowie
```

- **Windows 10/11 (x64 preview) & Linux (x86_64 preview)**: download the portable zip, AppImage, or `.tar.gz` from [GitHub Releases](https://github.com/wesleyel/flowie/releases/latest) or the [Downloads page](https://wesleyel.github.io/flowie/download.html).
- **Self-hosted sync server (Docker / GHCR)**:

```bash
docker compose up -d
docker compose exec flowie-server flowie-server token add laptop
```

- **Run from source** (requires Rust toolchain from `rust-toolchain.toml`):

```bash
git clone https://github.com/wesleyel/flowie.git
cd flowie
cargo run -p flowie-app
```

> **Mac & iOS App Store (Coming soon):** Signed, sandboxed App Store editions for Mac, iPhone, and iPad with native iCloud sync are in preparation and not yet live. In the meantime, all desktop, browser, and self-hosted Docker sync features are available as free, open-source builds here.

## Fast with big outlines

Measured on an Apple M4 with Bike's *Moby-Dick* outline imported five times, 13,505 bullets ([benchmark](crates/flowie-core/benches/large_outline.rs): `scripts/fetch-bench-data.sh`, then `cargo bench -p flowie-core --bench large_outline`):

| Benchmark | Result |
|---|---:|
| Import all 13,505 bullets | 42 ms |
| Lay out the whole outline, everything expanded | 1.3 ms |
| Save it to the database (in the background) | 99 ms |
| The outline in memory | 9.6 MB |
| Undo for the entire import | 0.4 MB |
| Read a 6.4 MB Markdown file | 6 ms |

Flowie draws only the rows on screen and computes every other row's height from its text, so the scrollbar is accurate before you scroll.

## What you can do

- **Write and organize.** Zoom in and out of any bullet with smooth animations; indent, collapse, drag, and multi-select bullets; switch between headings, to-dos, numbered lists, quotes, code blocks, and plain text via shortcuts or `/`; write notes, add images with captions, and undo everything.
- **Render math natively.** Type inline `$…$` and display `$$…$$` LaTeX rendered directly with RaTeX and KaTeX fonts, with a live preview while editing.
- **Connect ideas.** Link to any bullet with `[[` (with hover previews and backlinks), mirror bullets live across branches, autocomplete `#tags` and `@mentions`, and navigate daily journal pages with a calendar.
- **Find anything.** Press `⌘P` to jump to any bullet, starred page, or saved search — or create a new page. Filter by phrases, tags, people, to-dos, headings, notes, dates, and `changed:Nd`.
- **Keep and share your notes.** Import OPML, Markdown, and plain text (including Workflowy exports); export Markdown, OPML (preserving links and mirrors), or `.flowie` share packages with three-way merge; recover deleted items from the 30-day Trash.
- **Work your way.** Rebind every shortcut (including mouse side buttons), switch light/dark themes and accent colors, switch between English and 简体中文, and follow the built-in tutorial.
- **Collaborate with AI assistants.** Enable the built-in [MCP](https://modelcontextprotocol.io) server in **Settings → Agent** so assistants can read or make live, undoable edits to your outline.

<p align="center">
  <img src="website/images/08-dark-en-US.jpg" width="640" alt="Flowie dark theme with purple accent">
</p>

## Data and sync

- **Local-first by default.** Outlines are stored in a local SQLite database (`flowie.sqlite`) alongside content-addressed images, with automatic pre-upgrade backups (`VACUUM INTO`) across database format upgrades.
- **Self-hosted sync (`flowie-server`).** Multi-arch Docker images (`linux/amd64`, `linux/arm64`) are published to `ghcr.io/wesleyel/flowie-server` so you can sync desktop and browser clients over HTTPS behind Caddy or nginx, with field-level LWW merging and conflict copies.
- **Browser preview (OPFS + PWA).** The [hosted browser app](https://wesleyel.github.io/flowie/app/) runs `flowie-app` compiled to WebAssembly over local OPFS storage, works offline, and optionally syncs with your own `flowie-server` (or can be served via `flowie-server --web`).
- **Apple App Store & iCloud sync *(coming soon)*.** Signed App Store builds for macOS, iPhone, and iPad will add zero-setup iCloud private database sync once live.

See [Sync & Self-Hosting](docs/guide/sync.md) and [Where Data Lives](docs/guide/usage.md#where-data-lives) for details.

## Develop and contribute

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked
scripts/check-formats.sh
scripts/release-notes.sh --check
```

See [Building from Source](docs/dev/building.md) for platform prerequisites (macOS, Windows, Linux, iOS, Browser) and WebAssembly/Playwright checks, and [Releases & Packaging](docs/dev/releases.md) for CI, Docker, and release pipelines.

- Contribution workflow & CLA/licensing details: [`CONTRIBUTING.md`](CONTRIBUTING.md)
- Questions and ideas: [GitHub Discussions](https://github.com/wesleyel/flowie/discussions) · Bug reports: [GitHub Issues](https://github.com/wesleyel/flowie/issues)
- Security vulnerabilities: [`SECURITY.md`](SECURITY.md) / [GitHub Security Advisories](https://github.com/wesleyel/flowie/security/advisories/new)

## Documentation

- [Documentation Hub](docs/README.md)
- [Using Flowie](docs/guide/usage.md) — shortcuts, markup, search syntax, import/export, data paths
- [Sync & Self-Hosting](docs/guide/sync.md) — Docker (`ghcr.io/wesleyel/flowie-server`), `flowie-server`, browser OPFS, iCloud
- [AI Assistants (MCP)](docs/guide/mcp.md) — MCP setup, tools, undo, stability
- [Workspace Layout](docs/dev/workspace.md) & [Building from Source](docs/dev/building.md)
- [Releases & Packaging](docs/dev/releases.md) · [Versioning & Compatibility](docs/dev/versioning.md) · [Translating Flowie](docs/dev/translations.md)
- [Changelog](CHANGELOG.md) · [Privacy Policy](https://wesleyel.github.io/flowie/privacy.html) · [Terms of Use](https://wesleyel.github.io/flowie/terms.html) · [`llms.txt`](https://wesleyel.github.io/flowie/llms.txt)

## Credits and license

Flowie builds on [GPUI](https://gpui.rs), [RaTeX](https://github.com/erweixin/RaTeX), KaTeX fonts, and [Lucide](https://lucide.dev) icons.

Thanks to the [LINUX DO](https://linux.do) community for feedback and support.

© 2026 Wesley Yang. Flowie is licensed under the [GNU General Public License v3.0 or later](LICENSE); the app bundle lists every third-party license.

## Star History

<a href="https://www.star-history.com/?repos=wesleyel%2Fflowie&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&legend=top-left" />
 </picture>
</a>
