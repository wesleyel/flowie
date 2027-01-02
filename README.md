<p align="center">
  <img src="assets/icon.png" width="128" alt="Flowie icon">
</p>

<h1 align="center">Flowie</h1>

<p align="center">
  A fast, keyboard-first outliner for thinking in lists — local-first, native Rust, and under your control.
</p>

<p align="center">
  <a href="https://flowie.org/"><img src="https://img.shields.io/badge/website-flowie.org-3557e6" alt="Website"></a>
  <a href="https://flowie.org/app/"><img src="https://img.shields.io/badge/web%20app-try%20now-0EA5E9" alt="Browser Preview"></a>
  <a href="https://flowie.org/docs/"><img src="https://img.shields.io/badge/docs-EN%20%26%20%E4%B8%AD%E6%96%87-0b7285" alt="Documentation"></a>
  <a href="https://github.com/wesleyel/flowie/actions/workflows/ci.yml"><img src="https://github.com/wesleyel/flowie/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/wesleyel/flowie/pkgs/container/flowie-server"><img src="https://img.shields.io/badge/ghcr.io-flowie--server-2496ED?logo=docker&logoColor=white" alt="Docker Image on GHCR"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue" alt="License: GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20iOS%20%7C%20Windows%20%7C%20Linux%20%7C%20Web-lightgrey" alt="macOS, iOS, Windows, Linux, and Web">
</p>

<p align="center">
  <b>English</b> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="https://flowie.org/">Website</a> ·
  <a href="https://flowie.org/docs/">Docs</a> ·
  <a href="https://flowie.org/changelog/">Changelog</a> ·
  <a href=".github/CONTRIBUTING.md">Contributing</a>
</p>

---

Flowie brings nested outlining, bidirectional links, live LaTeX math, fast search, and AI tool access into one GPU-accelerated workspace. Zoom into any bullet as its own page, mirror ideas across branches, and keep everything in a local SQLite database on your own device.

It requires no account, no hosted cloud, and no tracking — and when you want multi-device sync, you can self-host `flowie-server` with a single Docker container.

<p align="center">
  <img src="https://flowie.org/images/demo/flowie-demo-en.svg" width="860" alt="In a website redesign outline, add and tag a task, outdent it, check it off, and fold a branch.">
</p>

## Why Flowie

| | What it means |
|---|---|
| **Local-first storage** | Outlines, images, and history live in a local SQLite database (or OPFS in the browser) with no account or tracking. |
| **Large outlines** | Built with Rust and [GPUI](https://gpui.rs). [Measure typing, folding, search and Markdown transfers](docs/dev/performance.md) on the same outline, or [compare releases](https://flowie.org/dev/performance/). |
| **Connected thinking** | Every bullet is a page; link with `[[` and backlinks, mirror bullets across locations, and keep daily journals. |
| **Math and rich blocks** | Inline `$…$` and display `$$…$$` LaTeX rendered natively as you type, plus headings, to-dos, code blocks, and images. |
| **Self-hosted sync** | Sync devices through your own `flowie-server` via [Docker (GHCR)](https://github.com/wesleyel/flowie/pkgs/container/flowie-server), with field-by-field offline merging. |
| **Keyboard and AI ready** | Every action has a customizable shortcut (including mouse side buttons) and a built-in [MCP](https://modelcontextprotocol.io) server. |

## Quick install & run

- **Mac, iPhone & iPad ([App Store](https://apps.apple.com/app/id6835913837))**: one-time Universal Purchase (no subscription) with iCloud sync and automatic updates.
- **macOS (Homebrew, open source)**:

```bash
brew install --cask wesleyel/tap/flowie
```

For the RC preview channel instead:

```bash
brew install --cask wesleyel/tap/flowie@rc
```

The Stable and RC casks are mutually exclusive. To switch, uninstall the other cask without `--zap` and avoid downgrades. [Homebrew 6 tap trust](https://docs.brew.sh/Tap-Trust): installing by fully qualified name trusts only that cask. If you already tapped the repository and use short names, first run `brew trust --cask wesleyel/tap/flowie` (or `brew trust --cask wesleyel/tap/flowie@rc`).

- **Windows 10/11 (x64 preview) & Linux (x86_64 preview)**: download the Windows package, AppImage, or `.tar.gz` from [GitHub Releases](https://github.com/wesleyel/flowie/releases/latest) or the [Downloads page](https://flowie.org/download/).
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

## What you can do

- **Write and organize.** Zoom in and out of any bullet with smooth animations; indent, collapse, drag, and multi-select bullets; switch between headings, to-dos, numbered lists, quotes, code blocks, and plain text via shortcuts or `/`; write notes, add images with captions, and undo everything.
- **Render math natively.** Type inline `$…$` and display `$$…$$` LaTeX rendered directly with RaTeX and KaTeX fonts, folding raw LaTeX away unless the cursor touches the formula.
- **Connect ideas.** Link to any bullet with `[[` (with hover previews and backlinks), mirror bullets live across branches, autocomplete `#tags` and `@mentions`, insert `/` templates, and navigate daily journal pages with a calendar.
- **Find anything.** Press `⌘K` to jump to any bullet, starred page, or saved search — or press `⌘⇧K` for the Command Palette. Filter by phrases, tags, people, to-dos, headings, notes, dates, and `changed:Nd`, or embed live `{{query …}}` views.
- **Keep and share your notes.** Import OPML, Markdown, and plain text (including Workflowy exports); export Markdown, OPML (preserving links and mirrors), or `.flowie` share packages with three-way merge; recover deleted items from the 30-day Trash.
- **Work your way.** Rebind every shortcut (including mouse side buttons), switch light, dark, and eye-care themes and accent colors, switch between English and 简体中文, and follow the built-in tutorial.
- **Collaborate with AI assistants.** Enable the built-in [MCP](https://modelcontextprotocol.io) server in **Settings → Agent** so assistants can read or make live, undoable edits to your outline.

## Credits and license

Flowie builds on [GPUI](https://gpui.rs), [RaTeX](https://github.com/erweixin/RaTeX), KaTeX fonts, and [Lucide](https://lucide.dev) icons.

Thanks to the [LINUX DO](https://linux.do) community for feedback and support. Security reports: [`.github/SECURITY.md`](.github/SECURITY.md).

© 2026 Wesley Yang. Flowie is licensed under the [GNU General Public License v3.0 or later](LICENSE); the app bundle lists every third-party license.

## Star History

<a href="https://www.star-history.com/?repos=wesleyel%2Fflowie&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=wesleyel/flowie&type=date&legend=top-left" />
 </picture>
</a>
