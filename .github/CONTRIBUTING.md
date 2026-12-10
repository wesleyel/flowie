# Contributing to Flowie

Bug reports, ideas and pull requests are welcome. Bring ideas to [Discussions](https://github.com/wesleyel/flowie/discussions); planned work is in the maintainer's [todo list](https://github.com/wesleyel/flowie/wiki) (in Chinese).

## Before you open a pull request

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --locked
cargo test --workspace --locked
```

CI runs these on macOS, Windows and Linux with warnings as errors, plus the other checks in [Building from Source](https://flowie.org/dev/building/#local-ci-checks) and `cargo deny check` (`deny.toml`).

- One topic per pull request.
- Add user-visible changes under `[Unreleased]` in `CHANGELOG.md` and, in Chinese, `CHANGELOG.zh-CN.md` (新增/变更/修复); say so in the PR if you can't write Chinese.
- UI text goes through `t!(…)` with keys in `crates/flowie-ui/locales/en.json` (and `zh-CN.json` if you can).
- Add new features to the tutorial (`crates/flowie-commands/tutorial/<locale>.md`).

## Project layout

See [docs/dev/workspace.md](../docs/dev/workspace.md). Keep a feature's state, actions and rendering together, and keep GPUI out of `flowie-core` and `flowie-doc`.

## Licensing of contributions

Flowie is licensed under the GNU General Public License v3.0 or later ([`LICENSE`](../LICENSE)).
The same code is also sold on the Mac App Store, whose terms don't sit well with the
GPL, so the project needs one extra permission from contributors:

> By submitting a contribution, you license it under the GPL-3.0-or-later **and**
> grant Wesley Yang a perpetual, worldwide, non-exclusive, royalty-free licence to
> distribute it, as part of Flowie, through the Mac App Store and other app stores
> under their terms.

Add a `Signed-off-by:` line to your commits (`git commit -s`) to confirm that you wrote
the change, or have the right to submit it, and agree to the above.
