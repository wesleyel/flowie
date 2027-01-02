# Distribution CI (validation, not submission)

Desktop packaging and signing remain in [Desktop Packages](../../.github/workflows/release.yml)
and `cargo xtask package`. This workflow consumes those existing release artifacts rather than
building Flowie again. It has no publishing job, personal access token, signing secret, or external
package repository write access.

## How to run

- Pull requests and pushes to `main` affecting distribution run offline tests and check that
  the six asset suffixes, the Inno Setup identity/scope and Linux desktop entry still match
  the manifest generator. Ordinary PRs neither fetch nor install released executables.
- After the desktop release's publish job, call the reusable **Distribution CI**
  (`.github/workflows/distribution-ci.yml`) with `tag: vX.Y.Z` or `tag: vX.Y.Z-rc.N`.
  It must run against the tag ref of this repository, and needs only
  `contents: read` and `attestations: read`. The check is post-publication and does not
  make a published release provisional or block a release already public.
- To repeat the validation, use Actions → **Distribution CI** → **Run workflow** on `main`,
  with a specific published desktop tag, e.g. `v1.3.0`. Do not select an arbitrary branch.
  Older desktop packages before the six-asset/provenance format are not eligible.
- The workflow rejects a draft, mutable release, mismatched prerelease flag, unknown asset,
  absent checksum/digest/attestation, wrong architecture, or unsafe archive path.
  It verifies every asset and the unified checksum file using GitHub's artifact attestation
  bound to `wesleyel/flowie/.github/workflows/release.yml` and the requested source tag ref.
  Only then does it render package-manager candidates. Native jobs use those checksums,
  or the manager's own checksum verification; they never run unchecked downloads.
- The run produces the **distribution-candidates** artifact (7-day retention), with
  `homebrew/Casks/`, stable-only `winget/`, explicitly staged `staged/scoop/` and
  `staged/aur/`, and `report.json`. These are validation copies, not changes to a tap or
  external repository. A green run does not authorize submission of any candidate.
  A staged manifest's presence is not a claim that its channel supports Flowie today.

Run the offline tests locally in a checkout:

```sh
bash scripts/devops/distribution/fixtures.sh
```

The workflow is orchestration only. The implementation lives in
`scripts/devops/distribution/`:

| Entry point | Responsibility |
|---|---|
| `fixtures.sh` | Check source contracts, offline Python fixtures, and Bash syntax |
| `prepare.py` | Verify immutable release assets, write candidate manifests and CI outputs |
| `homebrew.sh` | macOS native cask validation and lifecycle |
| `windows.ps1` | Windows native WinGet/Inno/ZIP validation and lifecycle |
| `linux.sh` | Linux native AppImage/tarball smoke and staged AUR layout |
| `distribution.py` | Shared validation, rendering and smoke-test logic |

The distribution validator uses the same tag classifier as Desktop Packages in
`scripts/devops/release/channels.py`; Linux dependencies use
`scripts/devops/shared/linux-deps.sh`. Native scripts require the prepared candidate
report and matching `VERSION` / `CHANNEL` values supplied by the workflow. Run them
only on disposable platform-specific CI runners, not on a personal installation.

## Coverage and channel policy

| Channel / supported architectures | Stable | RC | Nightly |
|---|---|---|---|
| macOS DMG / Homebrew arm64 and Intel x64 | Parse and install/uninstall local `flowie` cask; also parse `flowie@rc` fallback | Parse and install/uninstall `flowie@rc` | No publication or manager candidate |
| Windows Inno Setup x64 | WinGet multi-file manifest validation and local install/uninstall; check Add/Remove Programs version and MCP | Direct silent Inno Setup install/uninstall; same existing app and uninstall identity, not a side-by-side app | No manager candidate |
| Windows portable ZIP x64 | Check actual ZIP, extract, smoke-test; staged Scoop candidate with package-managed marker | Extract and smoke-test only | No manager candidate |
| Linux AppImage and tar.gz x86_64 | Verify both, run MCP smoke; staged AUR package-tree check | Verify and smoke both | No manager candidate |
| Web / Docker | Keep existing workflows; not duplicated here | Keep release-channel rules in their existing workflows | No manager candidate |
| App Store / TestFlight / MSIX / Flatpak / deb / rpm | Separate release work requires platform-specific checks | Private test/flight where applicable | No public distribution |

Homebrew 6 requires explicit trust before loading third-party casks. On the
clean CI runner, the native job regenerates and byte-compares the expected
casks from the verified release report, then uses `brew trust --cask` only for
those fully qualified items in its temporary local tap when the command is
available. It never disables tap trust or trusts the whole tap, and removes
the temporary item grants on exit (best effort on a discarded CI runner).
See [Homebrew Tap Trust](https://docs.brew.sh/Tap-Trust).

The Homebrew casks both target `Flowie.app` and conflict with each other. The RC cask may
consume a Stable version, but the Stable cask never consumes an RC. The existing tap update
logic owns which version is currently newest; the local validation cask intentionally checks
the tag supplied, and does not move the real tap backward.

WinGet uses the existing per-user Inno Setup EXE, not the portable ZIP. The Inno
application's registry product code remains `{69D14BEE-EAFF-4FE4-B125-071922C2D90F}_is1`;
the existing updater installs through the Inno uninstaller-aware path. RC uses the same
Windows installation identity, so it must not be submitted under a second parallel WinGet ID.
The candidate package ID `Flowie.Flowie` needs to be confirmed at first submission.

Scoop and AUR candidates **must not be submitted yet**. In-app updates must respect package
ownership; a staged candidate places `flowie.package-managed` next to the executable.
Old releases ignore this marker. CI verifies ZIP contents, corresponding manifest metadata,
and the Linux `PKGBUILD`'s unprivileged staged package tree; it does not assert actual Scoop,
`makepkg` or `pacman` installation, dependency completeness, or updater-marker behavior in
the old binary. Promote only after a release that respects this marker ships and passes
the corresponding real package-manager installation, update, uninstall and data-preservation
checks. The AUR runtime dependency list is an initial audit candidate, not a final lockfile.

The Windows/Linux desktop distribution remains x64/x86_64; ARM64 needs native artifacts,
runner smoke tests and update-manifest routing before either is advertised. The existing
Docker arm64 image does not imply an arm64 desktop build.

## What the maintainer needs to provide for publishing later

Nothing new is needed for the read-only checks under normal GitHub-hosted runner access.
If the checks expose an unavailable tool or lack of artifact attestations, fail visibly; do
not weaken checksum verification or skip failing platform tests.

1. **WinGet**: confirm the public package identifier and review/approve initial manifest
   submission. Microsoft's repository runs its own validation and moderation. Future
   publishing can use a least-privilege GitHub credential dedicated to a reviewed submission
   flow. Unsigned Inno is still an unsigned installer; if Windows signing is desired,
   choose a signing service or code-signing certificate and configure it in a protected
   environment. A successful manifest validation is not a SmartScreen guarantee.
2. **Scoop / AUR**: after the updater-marker/real manager tests, choose the GitHub bucket
   and AUR package name/owner, then arrange a scoped publishing credential in protected
   settings. No account or posting is needed for staging. AUR requires an Arch environment
   and reviewed runtime dependencies, source checksums and package metadata.
3. **Mac/iOS App Store and TestFlight**: existing signed `.pkg`/`.ipa` packaging and fastlane
   live in the private release repository (`FLOWIE_PRIVATE_DIR`). Keep distribution separate
   from public desktop CI. To automate those lanes, grant access to that repository and
   confirm the app records, bundle identifiers, team, existing signing/provisioning setup
   and App Store Connect API permissions. Use TestFlight for prerelease testing; App Store
   publication needs a separately approved release lane. Existing public
   `scripts/apple/package-check.sh` tests the Swift package without store credentials.
4. **Microsoft Store/MSIX**: first reserve the Store identity and create the initial
   Partner Center submission. Confirm the Package Identity/Publisher and Product ID,
   configure a narrow Entra/Partner Center API app and protected credential for updates.
   Implement the Store-owned updater and data-location tests, MSIX packaging/validation
   and certification before enabling a publishing lane. Store-signing and signing
   redistributable stand-alone MSIX/EXE packages are different.
5. **Flatpak/Flathub**: the maintainer must independently author the Flathub packaging and
   submission, choose/verify its reverse-DNS app ID, and disclose relevant AI usage under
   the current Flathub policy. This change does not generate a Flathub manifest, PR or
   submission text. Continue to use the existing Linux packages until that work is reviewed.
6. **deb/rpm**: choose repository hosting, supported distributions/architectures,
   signing and update ownership first; these formats do not exist in today's asset set.
   Add package generation, lint, install/upgrade/uninstall on clean native distributions
   and signing/provenance once the repository plan is chosen.

Enter any credentials only in the corresponding GitHub/environment or store
configuration, not in chat or commits.

## References

- [GitHub CLI artifact attestation verification](https://cli.github.com/manual/gh_attestation_verify)
- [GitHub Actions reusable workflows](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows)
- [Homebrew Cask Cookbook](https://docs.brew.sh/Cask-Cookbook) and [Checksum Requirements](https://docs.brew.sh/Checksum-Requirements)
- [WinGet manifest reference](https://learn.microsoft.com/en-us/windows/package-manager/package/manifest), [validate command](https://learn.microsoft.com/en-us/windows/package-manager/winget/validate), [install command](https://learn.microsoft.com/en-us/windows/package-manager/winget/install)
- [Scoop manifest format](https://github.com/ScoopInstaller/Scoop/wiki/App-Manifests)
- [Arch PKGBUILD](https://wiki.archlinux.org/title/PKGBUILD)
- [Microsoft Store CI](https://learn.microsoft.com/en-us/windows/apps/publish/msstore-dev-cli/github-actions)
- [Flathub requirements](https://docs.flathub.org/docs/for-app-authors/requirements)
