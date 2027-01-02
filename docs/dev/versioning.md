# Versioning and Compatibility

Releases follow [Semantic Versioning](https://semver.org/) (`X.Y.Z`, with `-rc.N` candidates), and every stored or network format has its own version. Nightly uses a separate main-branch build identity, not a release tag. See [channel selection](distribution.md#three-distinct-channels-stable--rc--nightly) and the [release runbook](releases.md).

## Version inventory

| Surface | Current | Defined in | Rule |
|---|---|---|---|
| Workspace marketing version | `1.3.1` | `Cargo.toml`; full released identities use `v*` tags and manifests | A workspace version alone does not mean Stable has shipped. |
| Standalone crates (`midrank`, `mathglyph`, `outlinemd`, `scrollmap`, `treeloom`) | `0.1.0` | `crates/<crate>/Cargo.toml`, root `[workspace.dependencies]`, `<crate>-v*` tags | Independent SemVer, dual-licensed `MIT OR Apache-2.0`, published to crates.io via `cargo xtask crate`. |
| SQLite database | `FORMAT = 6`, `MIN_READER = 6`, `BASELINE = 5` | `crates/flowie-core/src/store/mod.rs`, `formats/v*.sql` | Upgraded in place with a backup; an older build opens a newer database only if `min_reader <= FORMAT`. |
| `.flowie` package | `VERSION = 1` | `crates/flowie-core/src/package/mod.rs` | Newer major versions are refused; unknown optional fields are ignored. |
| Sync protocol | `VERSION = 1`, `/v1/…` | `crates/flowie-sync/src/wire.rs`, `crates/flowie-server/src/lib.rs` | Unknown fields and kinds are kept; breaking changes bump the version or add `/v2/`. |
| MCP | protocol `2025-11-25` (older ones negotiated) | `crates/flowie-app/src/agent/mcp.rs` | Clients read the tool list on connecting, so a minor release may rename or remove tools outright, without a deprecation period; the changelog says so first under **Changed**. |

## Release rules

- **Patch**: fixes only. No database, package or wire format change; no MCP break. A verified stable patch/hotfix may release directly without an RC; forward-port security fixes to active RC/main.
- **Minor**: features, and at most one database format step. An additive migration keeps `min_reader`, so older builds keep working (every write updates only the columns it knows, via `ON CONFLICT … DO UPDATE`); a non-additive one raises it, and older builds refuse the database.
- **Major**: breaking changes only.
- **Release candidates**: RC is the sole tagged prerelease channel; it may contain new features for a planned minor/major release as well as fixes and test feedback (patch RCs normally remain fixes-only). No separate Beta phase or required RC before a tested Stable patch. The database format is frozen at `rc.1`. Released `formats/v*.sql` snapshots and migrations are never edited. `cargo xtask check-formats` (in CI and releases) enforces this and rejects row-replacing writes (`INSERT OR REPLACE`).
- **Nightly**: experimental main builds with UTC date and monotonically ordered CI run/attempt; do not assign a public `v*` release tag. The schema may advance ahead of published builds. Until compatible lineage is established, back up and manually switch to/from Nightly with a proven compatible version or isolated test data. Nightly-to-Nightly only advances to newer runs with a nondecreasing core version.
- **Changelogs**: each RC lists changes since the previous RC; the final release sums them up. Published release notes and tags are not rewritten to correct later documentation.

**1.3.1-rc.1 exception:** the maintainer chose to preview opt-in formula fonts and other features in this patch-numbered RC. Its [published changelog](../../CHANGELOG.md#131-rc1---2027-01-02) records that exception; it does not change the normal fixes-only Stable patch policy or guarantee the features in a final Stable release. Future feature batches normally use a minor/major version.

## Database format upgrades

On opening an older database (1.0 or later), Flowie first saves `flowie.sqlite.backup-v<old>-<timestamp>` beside it (keeping the three newest), then upgrades in one transaction. If either step fails, the database is untouched. To roll back, quit and rename a backup to `flowie.sqlite`, then use the older Flowie. Opening a newer-format database never runs a downgrade migration. A compatible older reader may still edit it when the stored `min_reader` permits it; incompatible readers refuse it. Pre-1.0 databases (below `BASELINE = 5`) aren't upgraded: they are moved aside as `flowie.sqlite.old-<timestamp>` and a new outline starts.

To change the format, edit `SCHEMA` and append to `MIGRATIONS` in `crates/flowie-core/src/store/mod.rs`; that module's docs list the required tests.

## Preview components

Windows and Linux builds, self-hosted sync, the browser app (`flowie-app` on `gpui_web` / `web/`) and the Apple FFI/UI layer are previews: their UX, settings and internal details may change between minor releases, with manual steps noted in the changelogs. They still follow the database backup and migration rules above.
