# Flowie — agent guide

Flowie is a keyboard-first outliner written in Rust on GPUI (`gpui` `0.3.0`, with `third_party/gpui_platform_macos` patched for Mac App Store compliance).
It ships on macOS (App Store, GitHub releases, Homebrew cask), with Windows and Linux previews,
an in-development iOS app (`apple/`), and a browser preview (`web/`). It's a solo project; release
candidates use `X.Y.Z-rc.N` tags.

## Workspace

See [docs/dev/workspace.md](docs/dev/workspace.md) for the crate breakdown (`crates/*`), desktop module
layout (`crates/flowie-app/src/`), Apple (`apple/`) and browser (`web/`) layers, `third_party/`,
and the edit/commit/render data flow. The public website and bilingual documentation (<https://flowie.org>)
live in the companion website repository (`FLOWIE_SITE_DIR`), and App Store publishing assets live in
the private release repository (`FLOWIE_PRIVATE_DIR`).

## Commands

For local parallel agent work, prefix build and test commands below with
`scripts/build-pool --`. All linked worktrees share 10 tokens. Let the pool
schedule jobs directly without asking another agent for a slot.

```bash
scripts/build-pool --status
scripts/build-pool -j6 -- cargo test -p flowie-app --lib --locked
FLOWIE_WEB_FAST=1 scripts/build-pool -j6 --target-dir "${WEB_TARGET_DIR:?}" -- cargo xtask web build
scripts/build-pool -j10 --min 10 -- python3 scripts/bench/record.py --check
```

The default request takes 1–6 free tokens. Set job limits on the wrapper only.
Use a stable absolute WEB_TARGET_DIR pointing to the warm WASM target. The
wrapper otherwise keeps CARGO_TARGET_DIR or the current worktree's target.
Reuse the same directory, toolchain, flags and features across iterations.
Avoid cargo clean and per-run target directories. A busy target waits without
holding tokens. Use --cpu-only for independent non-Cargo commands and --timeout
SECONDS to exit with code 75 if still queued. Only participating commands count.
For an older linked checkout, invoke the main checkout's script by absolute path.

```bash
cargo run -p flowie-app                         # dev run; FLOWIE_DB=/tmp/x.sqlite for a scratch outline
cargo run -p flowie-debug -- shot --help        # standalone debug/screenshot binary (no debug-api feature)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings  # prefer `-- -D warnings` over `RUSTFLAGS` to keep build cache warm

# Fast local iteration (single-process `cargo test` avoids per-test macOS dyld/syspolicyd overhead on the big GPUI binary):
cargo test -p flowie-app --lib --locked         # unit tests in flowie-app; append `<name>` to filter
cargo test -p flowie-app --tests --locked       # static checks: i18n_check, store_keys, layering
cargo test -p flowie-editor -p flowie-ui --locked  # targeted lower-crate tests

# Process-isolated / CI-equivalent runs:
cargo nextest run -p flowie-debug --locked      # headless GPUI screenshot & perf tests (needs process isolation)
cargo nextest run --workspace --locked          # full CI test suite; add -E 'test(/name/)' to filter
cargo test --doc --locked -p midrank -p mathglyph -p outlinemd -p scrollmap -p treeloom --all-features  # doctests (nextest skips them)
cargo check -p flowie-core -p flowie-sync -p midrank -p mathglyph -p outlinemd -p scrollmap -p treeloom --no-default-features --target wasm32-unknown-unknown
cargo xtask crate check                         # standalone crates (midrank, mathglyph, outlinemd, scrollmap, treeloom) checks
cargo xtask check-formats                       # SQLite format snapshot & upsert checks
cargo xtask check-notes --check                 # verify CHANGELOG.md and CHANGELOG.zh-CN.md match
python3 scripts/bench/record.py --check         # verify docs/dev/benchmarks.json release snapshots
scripts/setup-wiki.sh                           # bootstrap local wiki/ clone (todo list), .to, excludes, and `to` CLI
```

Debug env vars: `FLOWIE_DB`, `FLOWIE_THEME`, `FLOWIE_WINDOW_SIZE`, `FLOWIE_SHOT_*` (screenshots).
External-repo env vars (never hardcode sibling paths): `FLOWIE_SITE_DIR`, `FLOWIE_PRIVATE_DIR`,
`FLOWIE_TAP_REPO`, `FLOWIE_WIKI_URL`, `FLOWIE_TO_GIT_URL` (see `.env.example`).
See <https://flowie.org/dev/building/> for platform toolchains, [docs/dev/performance.md](docs/dev/performance.md)
(<https://flowie.org/dev/performance/>) for benchmarks, and [docs/dev/releases.md](docs/dev/releases.md) for
packaging, Docker GHCR publishing, and release pipelines.

## Rules

- **Start new feature**: create task with `to` cli (group related subtasks under an existing parent node via `--parent`), tick it with `to done` before committing, and include `todo.txt` changes in the **same commit** as the corresponding code change.
- **Commit on `main`**, without feature branches. Push only when asked.
- **Atomic commits & Conventional Commits**: strictly follow the atomic-commit principle — one logical change per commit, never mixing unrelated fixes, features, or refactors. Focus on intent ("Why", not "What") and format every commit message using Conventional Commits:
  ```text
  <type>(<optional scope>): <description>

  [optional body explaining WHY, not WHAT]
  [optional footer(s) like Closes #123]
  ```
- **Before every commit**: for user-visible changes, add an `## [Unreleased]` entry in **both**
  `CHANGELOG.md` (`Added`/`Changed`/`Fixed`) and `CHANGELOG.zh-CN.md` (`新增`/`变更`/`修复`), which
  What's New shows in Chinese. Write changelog entries strictly from the user's perspective—describe
  direct experience and visible behavior only, without technical or implementation details (no APIs,
  storage/manifest formats, hashes, or internal architecture). Group entries by module under each
  section (e.g., `- **Performance**`, `- **UI**`, `- **Editor**`, `- **Sync**`, `- **iOS**` ->
  `  - **Short title**: ...`), and keep leading bold phrases short and punchy. Then run `fmt` and
  `clippy` as above.
- **Before every release**: run the benchmark suite (`python3 scripts/bench/record.py --version <X.Y.Z> --summary-en "…" --summary-zh "…"`,
  see [docs/dev/performance.md](docs/dev/performance.md)) to record the versioned snapshot in
  `docs/dev/benchmarks.json` and pass `python3 scripts/bench/record.py --check` before tagging `vX.Y.Z`.
- **Database compatibility**: follow [docs/dev/versioning.md](docs/dev/versioning.md) — keep `BASELINE = 5`,
  never edit released `formats/v*.sql` snapshots or earlier migrations, use column-preserving upserts
  (`ON CONFLICT … DO UPDATE`), and pass `cargo xtask check-formats`.
- **UI text & tutorial**: route strings through `t!(…)` (`crates/flowie-ui/locales/{en,zh-CN}.json`; for iOS,
  `apple/FlowieApp/Resources/Localizable.xcstrings` formatted via `swift scripts/apple/format-xcstrings.swift`),
  validate with `cargo test -p flowie-app --tests --locked`, and add new features to `crates/flowie-app/tutorial/<locale>.md`.
- **Docs scope**: `README.md` and `README.zh-CN.md` cover core features only (never add UX
  polish there). Internal architecture specs live in `docs/dev/`; public bilingual user and build guides live in
  the website repository (`FLOWIE_SITE_DIR`, <https://flowie.org/docs/>). All commands and docs referencing
  external repositories must use environment variables (`FLOWIE_SITE_DIR`, `FLOWIE_PRIVATE_DIR`, `FLOWIE_REPO`,
  `FLOWIE_TAP_REPO`, `FLOWIE_WIKI_URL`). Fix wording that a change makes wrong.
- **Feature requests**: clarify the requirement and record it in `todo.txt` via `to`
  ([docs/dev/wiki.md](docs/dev/wiki.md)); do not implement it unless asked.
- **Architecture**: keep a feature's state, actions, and rendering together, and avoid GPUI
  dependencies in new editing logic where possible (see [docs/dev/workspace.md](docs/dev/workspace.md)).

## Todo wiki

Tasks live in `todo.txt` at the repository root and export to `wiki/` (`TODO.md` via `to export`).
See [docs/dev/wiki.md](docs/dev/wiki.md) for setup (`scripts/setup-wiki.sh`), `to` workflow, and
format conventions. Group related work as subtasks under an existing parent task when applicable, and
always commit `todo.txt` changes in the same commit as the change itself. Never cite the wiki or
`todo.txt` task IDs in code, comments, or commit messages.

## Docs

- [docs/README.md](docs/README.md) — internal maintainer docs index
- [docs/dev/workspace.md](docs/dev/workspace.md) — workspace crates, desktop modules, Apple/web layers, data flow
- [docs/dev/outline-navigation.md](docs/dev/outline-navigation.md) — navigation history, zoom-out positioning, off-screen caret
- [docs/dev/ui-framework.md](docs/dev/ui-framework.md) — design tokens, themes, fonts, sizes
- [docs/dev/performance.md](docs/dev/performance.md) — benchmark suites (`bench-core`, `bench-app`, `bench-wiki`, `bench-sync`) and pre-release `benchmarks.json` snapshots
- [docs/dev/releases.md](docs/dev/releases.md) — desktop releases, Docker GHCR image, crates.io libraries, `flowie.org` sync, external release repos
- [docs/dev/distribution.md](docs/dev/distribution.md) — per-platform channels, packaging tools, signing options, and order of work
- [docs/dev/icloud.md](docs/dev/icloud.md) — CloudKit schema, image `Blob` records, schema deployment
- [docs/dev/versioning.md](docs/dev/versioning.md) — SemVer, SQLite migrations, package/wire/MCP compatibility
- [docs/dev/wiki.md](docs/dev/wiki.md) — todo wiki setup (`scripts/setup-wiki.sh`), `to` workflow, conventions
- [.github/CONTRIBUTING.md](.github/CONTRIBUTING.md) — contributor workflow and licensing
- <https://flowie.org/docs/> (`$FLOWIE_SITE_DIR`) — bilingual user guides, cheat sheets, Docker sync, MCP, benchmarks, and source build docs
