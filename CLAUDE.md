# Flowie — agent guide

Flowie is a keyboard-first outliner written in Rust on GPUI (`gpui-kit`'s `gpui-pre` snapshots).
It ships on macOS (App Store, GitHub releases, Homebrew cask), with Windows and Linux previews,
an in-development iOS app (`apple/`), and a browser preview (`web/`). It's a solo project; release
candidates use `X.Y.Z-rc.N` tags.

## Workspace

See [docs/dev/workspace.md](docs/dev/workspace.md) for the crate breakdown (`crates/*`), desktop module
layout (`crates/flowie-app/src/`), Apple (`apple/`) and browser (`web/`) layers, `third_party/`,
and the edit/commit/render data flow.

## Commands

```bash
cargo run -p flowie-app                         # dev run; FLOWIE_DB=/tmp/x.sqlite for a scratch outline
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked
cargo check -p flowie-core -p flowie-sync --no-default-features --target wasm32-unknown-unknown
scripts/check-formats.sh                        # SQLite format snapshot & upsert checks
scripts/release-notes.sh --check                # verify CHANGELOG.md and CHANGELOG.zh-CN.md match
scripts/setup-wiki.sh                           # bootstrap local wiki/ clone (todo list), .to, excludes, and `to` CLI
```

Debug env vars: `FLOWIE_DB`, `FLOWIE_THEME`, `FLOWIE_WINDOW_SIZE`, `FLOWIE_SHOT_*` (screenshots).
See [docs/dev/building.md](docs/dev/building.md) for platform prerequisites, data paths, and local checks,
and [docs/dev/releases.md](docs/dev/releases.md) for packaging, Docker GHCR publishing, and release pipelines.

## Rules

- **Start new feature**: create task with `to` cli. Tick it when completed.
- **Commit on `main`**, without feature branches. Push only when asked.
- **Atomic commits & Conventional Commits**: strictly follow the atomic-commit principle — one logical change per commit, never mixing unrelated fixes, features, or refactors. Focus on intent ("Why", not "What") and format every commit message using Conventional Commits:
  ```text
  <type>(<optional scope>): <description>

  [optional body explaining WHY, not WHAT]
  [optional footer(s) like Closes #123]
  ```
- **Before every commit**: for user-visible changes, add an `## [Unreleased]` entry in **both**
  `CHANGELOG.md` (`Added`/`Changed`/`Fixed`) and `CHANGELOG.zh-CN.md` (`新增`/`变更`/`修复`), which
  What's New shows in Chinese. Then run `fmt` and `clippy` as above.
- **Database compatibility**: follow [docs/dev/versioning.md](docs/dev/versioning.md) — keep `BASELINE = 5`,
  never edit released `formats/v*.sql` snapshots or earlier migrations, use column-preserving upserts
  (`ON CONFLICT … DO UPDATE`), and pass `scripts/check-formats.sh`.
- **UI text & tutorial**: route strings through `t!(…)`, validate `en.json` and `zh-CN.json` with
  `cargo test -p flowie-ui -p flowie-app i18n`, and add new features to `crates/flowie-app/tutorial/<locale>.md`
  (see [docs/dev/translations.md](docs/dev/translations.md)).
- **Docs scope**: `README.md`, `README.zh-CN.md`, `website/`, `llms.txt`, and App Store copy cover
  core features only (never add UX polish there). Area-specific docs live in `docs/`; fix wording
  that a change makes wrong.
- **Feature requests**: clarify the requirement and record it as one line in the wiki's `TODO.md`
  ([docs/dev/wiki.md](docs/dev/wiki.md)); do not implement it unless asked.
- **Architecture**: keep a feature's state, actions, and rendering together, and avoid GPUI
  dependencies in new editing logic where possible (see [docs/dev/workspace.md](docs/dev/workspace.md)).

## Todo wiki

The todo list lives in the [GitHub wiki](https://github.com/wesleyel/flowie/wiki): one `TODO.md`
(sections Now / Next / Later / Inbox) plus `Home.md` and `Archive.md`, and nothing else. `wiki/` is its
local clone (branch `master`, hidden from this repo via `.git/info/exclude` along with `.to`): edit,
commit (`todo: …`), and push inside `wiki/`, never add it here. Bootstrap with
`scripts/setup-wiki.sh`, then use `to`. Rules: order is priority (no `@high`), one line per task, notes two lines at most, labels
only for the area plus `#manual`, new ideas go to Inbox, tick tasks once done (`to done`) and
archive them weekly (`to archive`). Design notes belong in code comments or `docs/`.

Never cite the wiki (pages, sections, or task numbers) in code, comments, or commit messages.
See [docs/dev/wiki.md](docs/dev/wiki.md).

## Docs

- [docs/README.md](docs/README.md) — documentation index
- [docs/guide/usage.md](docs/guide/usage.md) — user guide: shortcuts, import/export, search, markup, data paths
- [docs/guide/sync.md](docs/guide/sync.md) — self-hosted sync server (`flowie-server` / Docker GHCR), browser storage and sync, iCloud
- [docs/guide/mcp.md](docs/guide/mcp.md) — MCP server tools and stability guarantees
- [docs/dev/workspace.md](docs/dev/workspace.md) — workspace crates, desktop modules, Apple/web layers, data flow
- [docs/dev/building.md](docs/dev/building.md) — platform toolchains, building, running, local checks
- [docs/dev/releases.md](docs/dev/releases.md) — desktop releases, Docker GHCR image, website deployment, App Store packaging
- [docs/dev/icloud.md](docs/dev/icloud.md) — CloudKit schema, image `Blob` records, schema deployment
- [docs/dev/versioning.md](docs/dev/versioning.md) — SemVer, SQLite migrations, package/wire/MCP compatibility
- [docs/dev/translations.md](docs/dev/translations.md) — UI localization and translation checks
- [docs/dev/wiki.md](docs/dev/wiki.md) — todo wiki setup (`scripts/setup-wiki.sh`), `to` workflow, conventions
- [CONTRIBUTING.md](CONTRIBUTING.md) — contributor workflow and licensing
