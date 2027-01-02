# Contributing to Flowie

Bug reports, ideas and pull requests are welcome. Bring ideas to
[Discussions](https://github.com/wesleyel/flowie/discussions); planned work lives in
the maintainer's [todo list](https://github.com/wesleyel/flowie/wiki) (in Chinese).
Report vulnerabilities [privately](SECURITY.md).

## Get started

- [Building from source](https://flowie.org/dev/building/) covers platform prerequisites,
  desktop, iOS simulator and browser builds.
- [Maintainer docs](../docs/README.md) map the architecture, data formats, UI and
  release pipelines.
- [Workspace layout](../docs/dev/workspace.md) explains crate/module boundaries.
  Keep a feature's state, actions and rendering together; keep GPUI out of
  `flowie-core` and `flowie-doc`.

## Before you open a pull request

Keep each PR focused on one topic. Describe how you verified the change and
what you could not test. Use the repository-pinned Rust toolchain and the
[platform-specific checks](https://flowie.org/dev/building/#local-ci-checks).

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

On Linux, exclude `flowie-ffi` when following the full desktop CI suite. CI
selects relevant checks by changed paths; platform jobs have their own crate
sets, and documentation-only changes skip the ordinary Rust CI workflow.
See [CI](workflows/ci.yml) for the exact matrix and `cargo deny check` policy
(`deny.toml`). For workflow changes, run the credential-free offline check
from the repository root:

```bash
python3 -B scripts/devops/check.py
```

- For user-visible app changes, add entries under `[Unreleased]` in both
  [English](../CHANGELOG.md) and [Chinese](../CHANGELOG.zh-CN.md) changelogs
  (新增/变更/修复); say so in the PR if you can't write Chinese.
- Route desktop/web UI text through `t!(…)` with keys in
  [en.json](../crates/flowie-ui/locales/en.json) and
  [zh-CN.json](../crates/flowie-ui/locales/zh-CN.json). iOS strings are in
  [Localizable.xcstrings](../apple/FlowieApp/Resources/Localizable.xcstrings).
- Keep the [desktop/web tutorial](../crates/flowie-app/tutorial/) and
  [iOS tutorial](../apple/FlowieKit/Sources/FlowieUI/Tutorials/) in step with
  the features users can access on those platforms.
- Follow [versioning and compatibility](../docs/dev/versioning.md) for changes
  to persisted or network formats; never edit released format snapshots.

## Licensing of contributions

Flowie is licensed under the GNU General Public License v3.0 or later ([`LICENSE`](../LICENSE)).
The same code is also sold on the Mac App Store, whose terms don't sit well with the
GPL, so the project needs one extra permission from contributors:

> By submitting a contribution, you license it under the GPL-3.0-or-later **and**
> grant Wesley Yang a perpetual, worldwide, non-exclusive, royalty-free licence to
> distribute it, as part of Flowie, through the Mac App Store and other app stores
> under their terms.

Tick the licensing box in the pull request template to confirm that you wrote the change,
or have the right to submit it, and agree to the above.
