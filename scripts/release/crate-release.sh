#!/usr/bin/env bash
# Maintainer CLI for testing, bumping versions, extracting release notes,
# tagging, and publishing Flowie's standalone crates.io libraries.
#
# Usage:
#   scripts/release/crate-release.sh status
#   scripts/release/crate-release.sh check [<crate>...]
#   scripts/release/crate-release.sh bump <crate> <version>
#   scripts/release/crate-release.sh notes <crate> [<version>]
#   scripts/release/crate-release.sh tag <crate>
#   scripts/release/crate-release.sh publish <crate> [--dry-run]
set -euo pipefail
cd "$(dirname "$0")/../.."

ALL_CRATES=(midrank mathglyph outlinemd scrollmap treeloom)

usage() {
  cat >&2 <<'EOF'
Usage: scripts/release/crate-release.sh <command> [args...]

Commands:
  status                        Show version, latest <crate>-v* tag, and changed files per crate.
  check [<crate>...]            Run scripts/ci/check-crates.sh for the selected (or all) crates.
  bump <crate> <version>        Bump version in crate Cargo.toml, root workspace.dependencies,
                                crate CHANGELOG.md, and refresh Cargo.lock.
  notes <crate> [<version>]     Print release notes for <version> (default: crate Cargo.toml version).
  tag <crate>                   Verify clean tree & checks, then create annotated <crate>-v<version> tag.
  publish <crate> [--dry-run]   Run cargo publish --locked -p <crate> [--dry-run].

Crates: midrank mathglyph outlinemd scrollmap treeloom
EOF
}

is_known_crate() {
  local needle=$1 c
  for c in "${ALL_CRATES[@]}"; do
    if [[ "$c" == "$needle" ]]; then
      return 0
    fi
  done
  return 1
}

require_crate() {
  local crate=${1:-}
  if [[ -z "$crate" ]] || ! is_known_crate "$crate"; then
    echo "crate-release: expected crate in (${ALL_CRATES[*]}), got '${crate}'" >&2
    exit 2
  fi
}

read_crate_version() {
  local crate=$1
  python3 - "$crate" <<'PY'
import sys
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib  # type: ignore[no-redef]

crate = sys.argv[1]
manifest = tomllib.loads((Path("crates") / crate / "Cargo.toml").read_text(encoding="utf-8"))
version = manifest.get("package", {}).get("version")
if not isinstance(version, str) or not version:
    print(f"crate-release: missing package.version in crates/{crate}/Cargo.toml", file=sys.stderr)
    sys.exit(1)
print(version)
PY
}

cmd_status() {
  if [[ $# -gt 0 ]]; then
    echo "crate-release: 'status' takes no arguments" >&2
    exit 2
  fi
  printf '%-12s %-12s %-22s %s\n' "CRATE" "VERSION" "LATEST TAG" "CHANGED FILES"
  local crate version latest_tag changed
  for crate in "${ALL_CRATES[@]}"; do
    version=$(read_crate_version "$crate")
    latest_tag=$(git -c versionsort.suffix=-rc tag -l "${crate}-v*" --sort=-v:refname | head -n 1 || true)
    if [[ -n "$latest_tag" ]]; then
      changed=$(git diff --name-only "${latest_tag}..HEAD" -- "crates/$crate" | wc -l | tr -d '[:space:]')
    else
      latest_tag="unreleased"
      changed=$(git ls-files -- "crates/$crate" | wc -l | tr -d '[:space:]')
    fi
    printf '%-12s %-12s %-22s %s\n' "$crate" "$version" "$latest_tag" "$changed"
  done
}

cmd_check() {
  bash scripts/ci/check-crates.sh "$@"
}

cmd_bump() {
  if [[ $# -ne 2 ]]; then
    echo "usage: scripts/release/crate-release.sh bump <crate> <version>" >&2
    exit 2
  fi
  local crate=$1 version=$2
  require_crate "$crate"

  python3 - "$crate" "$version" <<'PY'
import datetime
import re
import sys
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib  # type: ignore[no-redef]

SEMVER_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$")


def fail(msg: str) -> None:
    print(f"crate-release: {msg}", file=sys.stderr)
    sys.exit(1)


crate, new_version = sys.argv[1], sys.argv[2]
if not SEMVER_RE.match(new_version):
    fail(f"invalid version '{new_version}' (expected X.Y.Z or X.Y.Z-rc.N)")

crate_manifest_path = Path("crates") / crate / "Cargo.toml"
root_manifest_path = Path("Cargo.toml")
changelog_path = Path("crates") / crate / "CHANGELOG.md"

for path in (crate_manifest_path, root_manifest_path, changelog_path):
    if not path.is_file():
        fail(f"missing {path}")

# 1. Update crates/<crate>/Cargo.toml [package] version
crate_text = crate_manifest_path.read_text(encoding="utf-8")
old_crate_toml = tomllib.loads(crate_text)
old_version = old_crate_toml.get("package", {}).get("version")

lines = crate_text.splitlines(keepends=True)
in_package = False
replaced_pkg = 0
for idx, line in enumerate(lines):
    stripped = line.strip()
    if stripped.startswith("[") and not stripped.startswith("[["):
        in_package = stripped == "[package]"
        continue
    if in_package and re.match(r'^version\s*=\s*"[^"]+"', line):
        lines[idx] = re.sub(
            r'^(version\s*=\s*")([^"]+)(")',
            lambda m: f"{m.group(1)}{new_version}{m.group(3)}",
            line,
            count=1,
        )
        replaced_pkg += 1
        break

if replaced_pkg != 1:
    fail(f"could not locate [package] version in {crate_manifest_path}")

new_crate_text = "".join(lines)
if tomllib.loads(new_crate_text).get("package", {}).get("version") != new_version:
    fail(f"updated {crate_manifest_path} did not parse to version {new_version}")

# 2. Update root Cargo.toml [workspace.dependencies] single-line inline table
root_text = root_manifest_path.read_text(encoding="utf-8")
root_lines = root_text.splitlines(keepends=True)
in_ws_deps = False
replaced_ws = 0
dep_re = re.compile(
    rf'^({re.escape(crate)}\s*=\s*\{{[^}}\n]*?\bversion\s*=\s*")([^"]+)("[^}}\n]*\}}[ \t]*(?:#.*)?\r?\n?)$'
)
for idx, line in enumerate(root_lines):
    stripped = line.strip()
    if stripped.startswith("[") and not stripped.startswith("[["):
        in_ws_deps = stripped == "[workspace.dependencies]"
        continue
    if in_ws_deps:
        m = dep_re.match(line)
        if m:
            root_lines[idx] = f"{m.group(1)}{new_version}{m.group(3)}"
            replaced_ws += 1

if replaced_ws != 1:
    fail(
        f"expected 1 inline-table entry for '{crate}' under [workspace.dependencies] in Cargo.toml, found {replaced_ws}"
    )

new_root_text = "".join(root_lines)
col0_versions = re.findall(r'^version = "([^"]+)"', new_root_text, re.MULTILINE)
if len(col0_versions) != 1:
    fail(
        f"Cargo.toml must keep exactly 1 column-0 'version = \"...\"' line, found {len(col0_versions)}"
    )
if tomllib.loads(new_root_text).get("workspace", {}).get("dependencies", {}).get(crate, {}).get("version") != new_version:
    fail(f"updated Cargo.toml did not parse workspace.dependencies.{crate}.version == {new_version}")

# 3. Update crates/<crate>/CHANGELOG.md
changelog_text = changelog_path.read_text(encoding="utf-8")
version_heading_re = re.compile(rf"^## \[{re.escape(new_version)}\](?:\s|$)", re.MULTILINE)
unreleased_re = re.compile(r"^## \[Unreleased\][ \t]*$", re.MULTILINE)

if version_heading_re.search(changelog_text):
    new_changelog_text = changelog_text
    changelog_action = f"kept existing '## [{new_version}]'"
elif unreleased_re.search(changelog_text):
    unreleased_body = []
    in_unreleased = False
    for line in changelog_text.splitlines():
        if line.startswith("## ["):
            if in_unreleased:
                break
            if unreleased_re.match(line):
                in_unreleased = True
                continue
        if in_unreleased and not line.startswith("["):
            unreleased_body.append(line)
    if not "\n".join(unreleased_body).strip():
        fail(f"{changelog_path}: '## [Unreleased]' is empty; add release notes before bumping")
    today = datetime.date.today().isoformat()
    replacement = f"## [Unreleased]\n\n## [{new_version}] - {today}"
    new_changelog_text = unreleased_re.sub(replacement, changelog_text, count=1)
    changelog_action = f"promoted '## [Unreleased]' to '## [{new_version}] - {today}'"
else:
    fail(
        f"{changelog_path}: expected '## [Unreleased]' or '## [{new_version}]' heading"
    )

crate_manifest_path.write_text(new_crate_text, encoding="utf-8")
root_manifest_path.write_text(new_root_text, encoding="utf-8")
if new_changelog_text != changelog_text:
    changelog_path.write_text(new_changelog_text, encoding="utf-8")

print(f"Bumped {crate}: {old_version} -> {new_version} ({changelog_action})")
PY

  cargo metadata --format-version 1 >/dev/null
  cargo update -w
  echo "Updated Cargo.lock for $crate $version"
}

cmd_notes() {
  if [[ $# -lt 1 || $# -gt 2 ]]; then
    echo "usage: scripts/release/crate-release.sh notes <crate> [<version>]" >&2
    exit 2
  fi
  local crate=$1
  require_crate "$crate"
  local version=${2:-}
  if [[ -z "$version" ]]; then
    version=$(read_crate_version "$crate")
  fi

  python3 - "$crate" "$version" <<'PY'
import re
import sys
from pathlib import Path

SEMVER_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$")
LINK_REF_RE = re.compile(r"^\[[^]]+\]: ")

crate, version = sys.argv[1], sys.argv[2]
if not SEMVER_RE.match(version):
    print(f"crate-release: invalid version '{version}'", file=sys.stderr)
    sys.exit(1)

changelog_path = Path("crates") / crate / "CHANGELOG.md"
if not changelog_path.is_file():
    print(f"crate-release: missing {changelog_path}", file=sys.stderr)
    sys.exit(1)

heading_re = re.compile(rf"^## \[{re.escape(version)}\](?:\s|$)")
found = False
body_lines = []
for line in changelog_path.read_text(encoding="utf-8").splitlines():
    if line.startswith("## ["):
        if found:
            break
        if heading_re.match(line):
            found = True
            continue
    if found:
        if LINK_REF_RE.match(line):
            continue
        body_lines.append(line)

if not found:
    print(f"crate-release: {changelog_path} has no '## [{version}]' section", file=sys.stderr)
    sys.exit(1)

notes = "\n".join(body_lines).strip()
if not notes:
    print(f"crate-release: {changelog_path} section '## [{version}]' is empty", file=sys.stderr)
    sys.exit(1)

print(notes)
PY
}

cmd_tag() {
  if [[ $# -ne 1 ]]; then
    echo "usage: scripts/release/crate-release.sh tag <crate>" >&2
    exit 2
  fi
  local crate=$1
  require_crate "$crate"

  if [[ -n "$(git status --porcelain)" ]]; then
    echo "crate-release: working tree is not clean; commit or stash changes before tagging" >&2
    exit 1
  fi

  local version tag
  version=$(read_crate_version "$crate")
  tag="${crate}-v${version}"

  if git rev-parse -q --verify "refs/tags/${tag}" >/dev/null; then
    echo "crate-release: tag '${tag}' already exists" >&2
    exit 1
  fi

  bash scripts/ci/check-crates.sh "$crate"
  cmd_notes "$crate" "$version" >/dev/null

  git tag -a "$tag" -m "$crate $version"
  echo "Created tag ${tag}."
  echo "git push origin main ${tag}"
}

cmd_publish() {
  if [[ $# -lt 1 || $# -gt 2 ]]; then
    echo "usage: scripts/release/crate-release.sh publish <crate> [--dry-run]" >&2
    exit 2
  fi
  local crate=$1
  require_crate "$crate"
  local extra=()
  if [[ $# -eq 2 ]]; then
    if [[ "$2" != "--dry-run" ]]; then
      echo "crate-release: unknown flag '$2' (expected --dry-run)" >&2
      exit 2
    fi
    extra+=(--dry-run)
  fi
  if [[ -z "${CARGO_REGISTRY_TOKEN:-}" ]]; then
    if [[ -n "${CRATES_IO_TOKEN:-}" ]]; then
      export CARGO_REGISTRY_TOKEN="$CRATES_IO_TOKEN"
    elif [[ -f .env ]]; then
      local env_token
      env_token=$(python3 - <<'PY'
from pathlib import Path
for raw in Path(".env").read_text(encoding="utf-8").splitlines():
    line = raw.strip()
    if line.startswith("export "):
        line = line[len("export "):].strip()
    if line.startswith("CRATES_IO_TOKEN="):
        val = line.split("=", 1)[1].strip()
        if (val.startswith('"') and val.endswith('"')) or (val.startswith("'") and val.endswith("'")):
            val = val[1:-1]
        print(val)
        break
PY
)
      if [[ -n "$env_token" ]]; then
        export CARGO_REGISTRY_TOKEN="$env_token"
      fi
    fi
  fi
  cargo publish --locked -p "$crate" ${extra[@]+"${extra[@]}"}
}

cmd=${1:-}
if [[ -z "$cmd" || "$cmd" == "-h" || "$cmd" == "--help" ]]; then
  usage
  exit $([[ -n "$cmd" ]] && echo 0 || echo 2)
fi
shift

case "$cmd" in
  status)  cmd_status "$@" ;;
  check)   cmd_check "$@" ;;
  bump)    cmd_bump "$@" ;;
  notes)   cmd_notes "$@" ;;
  tag)     cmd_tag "$@" ;;
  publish) cmd_publish "$@" ;;
  *)
    echo "crate-release: unknown command '$cmd'" >&2
    usage
    exit 2
    ;;
esac
