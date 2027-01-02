# Flowie DevOps

GitHub Actions coordinates **when**, **where**, and **with which permissions** a job
runs. The command implementations are ordinary, reviewable files here, not multi-line
shell or Python pasted into YAML. Workflows keep matrices, conditions, environment and
secret wiring, concurrency, caches, tool installation, artifact actions and a few
simple commands in place. The scripts call the existing Rust `cargo xtask` engine;
they do not implement a second package/bundle system.

## Layout

| Directory | Responsibility / native entrypoints | Workflow |
|---|---|---|
| `release/` | `resolve.sh` version/outputs, `channels.py` Stable/RC SemVer, `package-{macos,linux}.sh`, `package-windows.ps1`, `publish-github.sh` immutable release, `nightly_stage.py` non-public staging, `resolve-homebrew.sh` and `update-homebrew.sh` | desktop release |
| `distribution/` | `distribution.py` verification + manifest rendering; `prepare.py`, `homebrew.sh`, `windows.ps1`, `linux.sh`, `fixtures.sh` | distribution validation (not publication) |
| `docker/` | `docker_ci.py` subcommands for image/toolchain/digest/alias selection and manifest publication | GHCR server image |
| `web/` | `generate-redirects.sh`, `publish-preview.sh`, cargo-about templates for Web/WASM license notices | web preview / Pages |
| `crates/` | `resolve.sh`, `verify.sh`, `check-token.sh`, `publish.sh`, `github-release.sh` | standalone crate release |
| `ci/` | Playwright version/install, standalone/Apple FFI checks, GPUI patch check, final job result gate | cross-platform CI |
| `shared/` | `linux-deps.sh` and `sync-site.sh` shared across workflows | Linux runners, website rebuild |

The security audit workflow intentionally retains its dedicated cargo-deny action
and single rustup install command. Developer tools for local builds, benchmarks,
Apple app source generation, and assets stay under their existing `scripts/` areas;
they are not release orchestration.

## One offline verification command

From anywhere within this checkout:

```bash
python3 scripts/devops/check.py
```

This checks all workflow script references and rejects multi-line inline `run:`
blocks or legacy DevOps paths, parses all Bash scripts (and PowerShell when available),
verifies the distribution/release contract, and runs each area's Python fixture suite
with separate module namespaces. Fixtures use local stubs for cargo, git, gh, curl,
Docker and other external operations; they never publish, deploy, tag, install on
the machine, or access real secrets. The lint job runs the same check. The individual
subdirectory unit tests can also be run with
`python3 -B -m unittest discover -s scripts/devops/<area> -v`.

The real packaging/lifecycle tests still belong to native GitHub Actions runners.
The Rust `rust-toolchain.toml`, Node lockfile, pinned third-party actions and tool
configuration remain their existing sources of truth. This directory changes
workflow organization, not product identity or release eligibility.

## Safety and execution contracts

- Official desktop publish/tap entrypoints require a checked stable or RC tag push.
  They keep draft uploads separate from finalized releases and never mutate a
  finalized release. Nightly is staged only from main and has no public publisher.
  Do not invoke publishing commands locally to test them.
- CI supplies inputs through step/job environment or quoted arguments. Each entrypoint
  uses explicit commands; no `eval`, string-generated shell programs or secret echo.
  `GITHUB_OUTPUT`, `GITHUB_ENV` and `GITHUB_STEP_SUMMARY` remain the workflow
  contracts. Credentials and job environments are still scoped by the workflow.
- Linux dependencies and the site rebuild hook each have exactly one shared script.
  Code signing/notarization and installer rules stay in xtask. The release workflow's
  artifact attestation identity (workflow file path) is unchanged.
- For workflow changes, run the offline checks first, then use the appropriate
  existing CI/PR. Manual test packages, Nightly staging, tag releases, crates publish,
  website deployment and image push are distinct authorized operations—not tests.
  See [releasing](../../docs/dev/releases.md) and
  [distribution validation](../../docs/dev/distribution-ci.md).
