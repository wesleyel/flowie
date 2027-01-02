# Flowie documentation

## Using Flowie

The companion website hosts the public bilingual guides:
[English](https://flowie.org/docs/) · [简体中文](https://flowie.org/zh-cn/docs/).
Start there for [getting started](https://flowie.org/guide/getting-started/),
[keyboard shortcuts](https://flowie.org/guide/cheatsheet/),
[sync](https://flowie.org/guide/sync/) and [MCP](https://flowie.org/guide/mcp/).

Here in the app repository, these are the engineering and release references.
They describe the current source, which may be ahead of Stable; check the
[changelog](../CHANGELOG.md) or the release tag for the version you installed.

## Build and contribute

| Guide | Covers |
|---|---|
| [Building from source](https://flowie.org/dev/building/) | Toolchains, desktop, iOS simulator, WebAssembly and local CI |
| [Contributing](../.github/CONTRIBUTING.md) | PR checks, localization, tutorials and licensing |
| [Security](../.github/SECURITY.md) | Private vulnerability reporting and network/data boundaries |
| [Workspace layout](dev/workspace.md) | Rust crates, module layering, Apple and browser layers |
| [DevOps entrypoints](../scripts/devops/README.md) | Workflow scripts and offline verification |

## Architecture and behavior

| Guide | Covers |
|---|---|
| [Outline navigation](dev/outline-navigation.md) | History, zoom and an off-screen editing caret |
| [UI framework](dev/ui-framework.md) | Themes, type, controls and settings |
| [Formula typography](dev/formula-fonts.md) | Formula font choices, fallback, local persistence and test scope |
| [Performance and benchmarks](dev/performance.md) | Seven timed actions, benchmark suites and release snapshots |
| [iCloud sync internals](dev/icloud.md) | CloudKit records, images and schema changes |
| [MCP design](dev/mcp.md) | Tool contract, stdio/HTTP, images and security boundaries |
| [Versioning and compatibility](dev/versioning.md) | SemVer, schema migrations, backups and protocol compatibility |

## Release and distribution

| Guide | Covers |
|---|---|
| [Releases and packaging](dev/releases.md) | Desktop packages, GitHub, Docker, browser, crates and separate Apple store tooling |
| [Distribution channels](dev/distribution.md) | Stable, RC, Nightly, update ownership and staged package-manager plans |
| [Distribution CI](dev/distribution-ci.md) | Immutable-asset validation and native lifecycle checks, not store submissions |
| [Todo wiki](dev/wiki.md) | Maintainer task-list workflow |

Public guide changes belong in the companion website repository
(`FLOWIE_SITE_DIR`); private App Store publishing assets belong in
`FLOWIE_PRIVATE_DIR`. See [workspace layout](dev/workspace.md#other-directories).
