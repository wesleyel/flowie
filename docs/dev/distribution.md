# Distribution Channels & Packaging Tools

Channel selection, package ownership and platform plans. Use the [release runbook](releases.md) for current build/publish steps and [Distribution CI](distribution-ci.md) for validation. Proposed channels below are not installation options today; check the linked official policies before implementing them.

## Supported packages and update owner

| Platform | Current distribution | Updates | In validation/planning only |
|---|---|---|---|
| macOS | Direct DMG (arm64 or Intel x64), Homebrew tap, Mac App Store | Direct updater / corresponding cask / App Store | Additional store CI; no public Nightly cask |
| Windows | Unsigned per-user x64 installer and portable ZIP | Direct updater (installer or portable replacement) | Stable WinGet validation, signing, Scoop staging, MSIX and ARM64 work |
| Linux | x86_64 AppImage and tar.gz | Direct updater | AUR staging, ARM64 artifacts/routing, other package formats |
| iPhone, iPad | App Store | App Store; separately approved TestFlight | Automated store release lane |
| Browser, server | Rolling Web at `flowie.org/app/`, server image on GHCR | Browser app refresh / Docker image tags | Not desktop RC/Nightly packages |

Choose direct downloads through [GitHub releases](https://github.com/wesleyel/flowie/releases)
or the [download page](https://flowie.org/download/). Direct copies can use their
in-app updater; recognized manager-installed copies should be upgraded by their
manager. Stable is recommended for real data. RC is opt-in, and Nightly is
currently staging only. Back up before changing channels; do not purge data or
force a downgrade to switch versions. See [security](../../.github/SECURITY.md).

Keep `cargo xtask package` as the desktop packaging entry point and call each platform's native tool from it. Existing tool decisions:

| Tool | Decision | Reason |
|---|---|---|
| [Inno Setup](https://jrsoftware.org/isinfo.php) | Use | Per-user install without admin rights. [Zed](https://github.com/zed-industries/zed/blob/main/script/bundle-windows.ps1), also on GPUI, ships its Windows build this way |
| [Velopack](https://docs.velopack.io/getting-started/rust) | Skip | Needs the .NET SDK to pack and replaces the updater and manifests Flowie already has |
| [cargo-packager](https://github.com/crabnebula-dev/cargo-packager) | Skip | Would duplicate desktop packaging/signing and smoke-test integration already in `xtask` |
| [cargo-dist](https://github.com/axodotdev/cargo-dist) | Skip | Would replace release orchestration rather than add the missing formats |
| [nFPM](https://nfpm.goreleaser.com/) | Only if `.deb` / `.rpm` are wanted | One config for both formats |

## Three distinct channels: Stable / RC / Nightly

Keep one app identity and packaging pipeline. Stable and RC select from immutable
published releases, while Nightly is an explicitly separate main-branch opt-in.

| Channel | Eligible version | Selection | Legacy endpoint | Canonical endpoint |
|---|---|---|---|---|
| Stable (default) | `vX.Y.Z` including patch releases, published prerelease=false | highest SemVer | `latest.json` | `stable.json` |
| RC (opt-in) | Stable tags plus published `vX.Y.Z-rc.N`, prerelease=true for RC | highest SemVer including Stable | `candidate.json` | `rc.json` |
| Nightly (experimental; staging only) | `X.Y.Z-nightly.YYYYMMDD.RUN_NUMBER.RUN_ATTEMPT` from main | CI run/attempt, nondecreasing core | none | `nightly.json` reserved; no public feed yet |

There is no separate desktop Alpha/Beta phase or `-beta.N` tag. RC is the sole
tagged prerelease channel for feature and fix testing; a minor/major batch can
advance through RCs, preserving database schema freeze after RC1. Patch RCs
normally contain fixes only; a verified stable patch/hotfix may skip RC. See the
explicit 1.3.1-rc.1 exception in [versioning](versioning.md#release-rules).
1.3.1 upgrades 1.3.0; 1.4.0-rc.10 > rc.2, final > rc.10.
Stable 1.3.1 does not replace 1.4.0-rc.1: forward-port security fixes.
See [versioning.md](versioning.md).

- Publish all assets, verify SHA-256 and attestations, then finalize draft release.
  Stable alone may be GitHub latest. Validate tag and prerelease flag; no draft,
  malformed tag, nightly build, missing asset or outage permits cross-channel fallback.
- Site and CDN publish `latest.json` and `candidate.json` byte-equivalent to the
  canonical feeds. Stable history excludes RC. RC includes candidate and stable history.
  Immutable asset URLs/checksums, assets before manifest.
- Old `update_prereleases` maps false=Stable/true=RC. The new `update_nightly` is
  independent, off for a legacy configuration. Switches are mutually exclusive (both off =
  Stable); fresh direct RC/Nightly builds default to their channel. RC→Stable waits for a
  final version newer than installed RC, no downgrade. In-flight checks are invalidated.
- Nightly may contain incompatible data/schema: no automatic install across Nightly
  until lineage/schema compatibility is established. Back up and use scratch
  `FLOWIE_DB` or a proven compatible manual install, never data purge. Within Nightly
  require strictly increasing run/attempt and nondecreasing marketing core; dates do
  not determine upgrade ordering (reruns can arrive late).
- Browser remains rolling Web preview, distinct from desktop RC/Nightly. App Store and
  TestFlight use Apple-managed Stable/public and testing controls.

### Nightly staging and future publication gate

Daily workflow skips unless repository variable `FLOWIE_ENABLE_NIGHTLY_STAGING=true`;
manual workflow_dispatch `nightly=true` on main stages the same six desktop assets,
pinned to the current workflow SHA. Version is workspace core plus UTC date, run
number/attempt; do not guess the next core (bump intentionally before public Nightly).
Binary embeds the exact package version. macOS marketing version remains numeric
triple, CFBundleVersion uses git build count; Windows Inno AppVersion contains full
identity, VersionInfoVersion remains numeric.

Stage checks six nonempty assets, emits SHA256SUMS and `nightly-staging.json` with
`channel:nightly`, `published:false`, `prerelease:true`, `source:main`, version,
full SHA, run number/attempt and exact asset names/sizes/digests, no URLs. Seven-day
Actions artifacts, never a public update repository. Schedule no credentials/signing
secrets; manual signing requires protected release approval. Attestations distinguish
provenance from OS signatures. Stage does not create a tag/release, update package
managers, or trigger site/R2 publication.

A future explicitly authorized publisher requires approved native signing/notarization,
Windows Authenticode, full platform tests and attestations, separate least-privilege R2
token and protected approval. It must upload verified immutable
`nightly/<version>/<filename>` objects before publishing `nightly.json`. Reader checks
`channel:"nightly"`, `published:true`, `prerelease:true`, `source:"main"`, full
lowercase 40-hex commit and run/attempt matching version, six exact platform assets
with positive size, digest and `https://media.flowie.org/nightly/<version>/...` URL.
No tag/GitHub fallback. Public pointer absent/invalid/partial = unavailable. Separate
pipeline (not GitHub release list); use R2 conditional writes to prevent pointer
rollback, reject duplicate SHA unless intentionally rerun, retain 30 days/recent 7–14
approved builds while never deleting pointed-to objects. No Nightly cask yet.

Sources: [GitHub schedules](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows),
[immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases),
[R2 conditional writes](https://developers.cloudflare.com/r2/api/s3/conditional-operations/),
[R2 lifecycle](https://developers.cloudflare.com/r2/buckets/object-lifecycles/),
[Apple version number](https://developer.apple.com/help/glossary/version-number/),
[Apple CFBundleVersion](https://developer.apple.com/documentation/BundleResources/Information-Property-List/CFBundleVersion),
[Inno AppVersion](https://jrsoftware.org/ishelp/topic_setup_appversion.htm).

### Maintaining the channel split

- Keep site aliases and independent Nightly unavailable/valid/partial checks.
- Preserve the historical `flowie@beta -> flowie` rename; do not resurrect Beta
  or silently switch Stable users to RC. Casks conflict, share app identity and
  local data, and are selected explicitly. Verify the tap independently of GitHub.
- Keep native test packages, [Distribution CI](distribution-ci.md), updater and
  install/uninstall tests (no data purge) ahead of external manager submissions.
  Never rerun a pre-split tag workflow (it can write RC into Stable). Old Homebrew
  binaries without ownership detection should use brew, not self-update.
- Public Nightly publication remains a separately authorized future operation;
  staging does not publish.

## Constraint: the in-app updater

`services/updater/desktop.rs` replaces the running executable in place. That works for the DMG, zip, AppImage and tar.gz, but not for files another package manager owns:

- **winget with the current zip**: winget tracks portable packages and refuses to remove one that was modified unless `--force` is passed, so an in-app update would break the next winget operation. Ship an installer instead of submitting the zip.
- **Microsoft Store, Flatpak, `.deb`, `.rpm`**: the install location isn't writable by the app. These builds must turn off self-update and point to their channel, as `UpdateKind::AppStore` does on the Mac.
- **Windows installer**: an installed copy (recognized by `unins000.exe` next to `Flowie.exe`) downloads the new installer and runs it after quitting, so the version listed in Windows Settings (and read by winget) stays right. A portable copy keeps replacing `Flowie.exe`.

The desktop host can disable self-update with compile-time `FLOWIE_PACKAGE_MANAGED=1`
(source packages), runtime `FLOWIE_PACKAGE_MANAGED=1` (persistent launcher wrapper),
or a sibling `flowie.package-managed` marker (installed by a package manager).
Flatpak/Snap packaging is detected on Linux. On macOS, Homebrew app artifacts create a
Caskroom symlink to the installed .app; we verify that exact path, the Stable/RC and historical Beta
cask tokens, standard Intel/Apple Silicon Caskroom paths and configurable
`HOMEBREW_CASKROOM` / `HOMEBREW_PREFIX`. No signed app bundle mutation.
The native macOS test must verify the Caskroom layout, custom appdir and custom prefix
under Finder launch; the latter may require explicit environment/configuration.
Do not assume a process run from Finder inherited shell variables. An old app without
this protection must use the package manager manually.

A WinGet-managed installation of the Inno EXE needs an installation-time marker that
persists through upgrades, e.g. a tested `/MANAGEDBY=winget` installer option. Direct
installer copies retain self-update. Scoop/Arch binary packages must provide an
equivalent marker or launcher. For future source-built packages prefer compile-time
disablement. Provide a manager-specific update hint in a later UX pass.

## Windows

The installer (`assets/windows/flowie.iss`) sets up the Start menu entry, uninstaller and `.flowie` association. Neither it nor the zip is signed yet.

Possible signing routes (check [Microsoft's current signing options](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options)
for account, region, key-storage and cost requirements):

| Option | Decision to verify |
|---|---|
| Microsoft Store / MSIX | Store signing applies to the Store package; separate from signing the direct EXE |
| [SignPath Foundation](https://signpath.org/terms) | Confirm eligibility in light of the paid App Store edition and the service's review/approval requirements |
| [Azure Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart) | Confirm individual account/region eligibility and current pricing |
| Commercial code-signing certificate | Confirm identity validation, key custody, cost and renewal |

A signature does not guarantee a warning-free Windows installation. GitHub
provenance attestations are not Authenticode signatures.

Order of work:

1. Define the manager marker and submit the Stable installer to [winget](https://learn.microsoft.com/en-us/windows/package-manager/package/repository). The first manifest is submitted by hand; later ones can come from [winget-releaser](https://github.com/vedantmgoyal9/winget-releaser), which needs a classic token with `public_repo`.
2. Apply to SignPath, or publish an MSIX in the Store. The Store path also needs a self-update switch-off and a check of where packaged apps keep their data.
3. ARM64 build on the `windows-11-arm` runner.

## Linux

1. **arm64 AppImage and tar.gz**: choose a supported native ARM runner and preserve the existing glibc 2.35 compatibility baseline (see the desktop packaging workflow). The updater and site also need per-architecture assets: `linux_appimage` and `linux_tar_gz` in the update manifest don't name an architecture, so an arm64 build would currently be offered the x86_64 file.
2. **Install script (proposed)**: a reviewable entrypoint that verifies the release checksum before unpacking the tar.gz into `~/.local`. In-app updates can keep working because the files stay user-owned. No such public Flowie script exists yet.
3. **Flathub**: the best-known Linux app store, but its [requirements](https://docs.flathub.org/docs/for-app-authors/requirements) currently mean:
   - The manifest must not contain AI-generated or AI-assisted content, and AI tools must not open the pull request or write its text. **Coding agents must not prepare this submission**; the maintainer has to write it.
   - AI-generated code in the app itself must be disclosed, and reviewers may reject on that basis.
   - `flowie.spokey.cn` isn't in reverse-DNS order. An ID such as `org.flowie.Flowie`, verified through `flowie.org`, is needed, and the ID can't be changed later without resubmitting.
4. **`.deb` / `.rpm`**: defer until a signed repository is hosted. Without a hosted package repository they don't update themselves.

## macOS

DMG, the project tap and App Store already cover the platform. Stay on the project
tap until the app meets the current [Homebrew acceptance policy](https://docs.brew.sh/Package-Acceptance-Policy)
for official cask submission. Do not infer eligibility from a past star count.

## Package manager implementation priorities (beyond the first channel split)

| Priority | Package/channel | Reuse | Requirements and acceptance |
|---|---|---|---|
| P0 | Homebrew project tap `flowie` / `flowie@rc` | arm64/x64 notarized DMGs | Dual checksums, mutually exclusive casks, independent heads, exact app ownership detection; keep the project tap pending official submission eligibility. |
| P1 | WinGet Stable (proposed ID `Flowie.Flowie`, verify uniqueness) | x64 Inno Setup EXE | Do not change fixed Inno AppId `{69D14BEE-EAFF-4FE4-B125-071922C2D90F}`, per-user install, Publisher Flowie; validate ARP ProductCode, installer SHA-256, silent install/upgrade/uninstall. First submit [manifest](https://learn.microsoft.com/windows/package-manager/package/manifest) by hand; no RC ID pointing to the same ARP identity. RC continues direct through website/GitHub for now. |
| P1 | [Mac/iOS App Store and TestFlight](releases.md#apple-app-store-and-testflight-separate-from-github-desktop-releases) | Existing Apple targets | Keep Apple-controlled updates and same product; unique build numbers, approved beta testing and App Review. Public desktop CI does not upload store builds. |
| P2 | [Scoop](https://github.com/ScoopInstaller/Scoop/wiki/App-Manifests) private bucket `flowie` / `flowie-rc` | x64 zip | Hash, `architecture`, checkver/autoupdate canonical channel manifests, package-owned filesystem; no self-replace. Use [versions bucket](https://github.com/ScoopInstaller/Versions) only when eligible. |
| P2 | [AUR](https://wiki.archlinux.org/title/AUR_submission_guidelines) `flowie-bin` / optional `flowie-rc-bin` | x86_64 tar.gz | PKGBUILD/.SRCINFO, SHA-256, dependencies, desktop/icon/mime install, conflicts/provides, clean chroot and version ordering `rc.10 > rc.2`; publish arm64 only after native artifacts and manifests exist. |
| P3 | [Microsoft Store](https://learn.microsoft.com/windows/apps/publish/package-flights) MSIX, test flights for RC | Windows x64; arm64 later | MSIX packaging and identity, Store signing, update ownership, packaged data/URI support. |
| P3 | [Chocolatey](https://docs.chocolatey.org/docs/create-packages/) `flowie` | Stable Inno, prerelease opt-in | SHA-256 and unattended installer/uninstaller, prerelease version mapping tested; support only if demand merits. |
| P3 | apt/rpm/Snap | Native Linux package | Signed repository metadata (not just bare .deb/.rpm download), supported distro targets and dependency matrix; separate repo/track; Debian mapping `1.4.0~rc.10-1 < 1.4.0-1`. Snap [stable/beta tracks](https://snapcraft.io/docs/channels/) after sandbox/GPU tests. |
| Hold | Flathub `org.flowie.Flowie` (proposed) | Source packaging | Verified app ID, desktop/metainfo, sandbox permissions/portals/GPU, no self-updating; [current Flathub rules](https://docs.flathub.org/docs/for-app-authors/requirements) prohibit AI-assisted submission manifest/PR/review content. Maintainer must write it personally and disclose AI-generated application code as required. |

Signing: macOS Developer ID + notarization support already exists; verify the actual release signatures. Windows Authenticode is an
independent trust/signing task; confirm signing eligibility and costs from [Microsoft's
current options](https://learn.microsoft.com/windows/apps/package-and-deploy/code-signing-options).
GitHub artifact attestations establish build provenance, not OS code signatures;
verify using `gh attestation verify <asset> --repo wesleyel/flowie`. Every package
manifest pins the exact immutable artifact URL and SHA-256. The direct updater refuses
installation without a full SHA-256, and verifies the downloaded file before replacement. Do not place package manager
credentials in general CI jobs; separate environment/tokens and dry-run packaging before
a real release. Linux and Windows native arm64 must be added end-to-end (build, exact
manifest key, updater and website); never feed x64 packages to an arm64 native client.

## Release page and website

- GitHub releases open with a badge table (`cargo xtask check-notes <version> --github`): one row per platform, brand-colored badges for the recommended package and gray for alternatives. Candidates leave out the App Store and browser rows, which only carry stable versions. The English and Chinese changelogs below it are collapsed by default.
- `flowie.org/download/` uses one platform × edition table and highlights the visitor's row. Its badges come from the release assets at build time.
- When adding a package format, update `render_downloads` in `xtask/src/notes.rs`, `RELEASE_SUFFIXES` in `xtask/src/checksum.rs`, the asset lists in `$FLOWIE_SITE_DIR/scripts/sync-upstream.mjs` and `sync-r2.mjs`, and `packagesOf` in `DownloadPage.astro`.
