#!/usr/bin/env bash
# Validate metadata, packaging, lints, tests, doctests, wasm, and docs for the
# standalone workspace crates published to crates.io.
#
# Usage:
#   scripts/ci/check-crates.sh [--quick] [crate...]
#
# Defaults to: midrank mathglyph outlinemd scrollmap treeloom.
# With --quick, only manifest/file/package-list checks run (fast for CI lint).
set -euo pipefail
cd "$(dirname "$0")/../.."

ALL_CRATES=(midrank mathglyph outlinemd scrollmap treeloom)
QUICK=0
CRATES=()

usage() {
  cat >&2 <<'EOF'
Usage: scripts/ci/check-crates.sh [--quick] [crate...]

Crates: midrank mathglyph outlinemd scrollmap treeloom
  --quick   Run manifest, required-file, and cargo package --list checks only.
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

while [[ $# -gt 0 ]]; do
  case "$1" in
    --quick)
      QUICK=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    -*)
      echo "check-crates: unknown option '$1'" >&2
      usage
      exit 2
      ;;
    *)
      if ! is_known_crate "$1"; then
        echo "check-crates: unknown crate '$1' (expected one of: ${ALL_CRATES[*]})" >&2
        exit 2
      fi
      CRATES+=("$1")
      shift
      ;;
  esac
done

if [[ ${#CRATES[@]} -eq 0 ]]; then
  CRATES=("${ALL_CRATES[@]}")
fi

python3 - "${CRATES[@]}" <<'PY'
import re
import subprocess
import sys
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib  # type: ignore[no-redef]

SEMVER_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$")
REQUIRED_FILES = ("README.md", "CHANGELOG.md", "LICENSE-MIT", "LICENSE-APACHE")
REQUIRED_PACKAGE_FILES = ("Cargo.toml", "README.md", "LICENSE-MIT", "LICENSE-APACHE")

crates = sys.argv[1:]
errors = []

root_manifest_path = Path("Cargo.toml")
try:
    root_text = root_manifest_path.read_text(encoding="utf-8")
    root_toml = tomllib.loads(root_text)
except Exception as exc:
    print(f"check-crates: failed to parse {root_manifest_path}: {exc}", file=sys.stderr)
    sys.exit(1)

workspace_deps = root_toml.get("workspace", {}).get("dependencies", {})

# web/vite.config.ts matches `/^version = "([^"]+)"/m` against root Cargo.toml.
col0_versions = re.findall(r'^version = "([^"]+)"', root_text, re.MULTILINE)
if len(col0_versions) != 1:
    errors.append(
        f"Cargo.toml: expected exactly 1 column-0 'version = \"...\"' line, found {len(col0_versions)}"
    )

for crate in crates:
    crate_dir = Path("crates") / crate
    manifest_path = crate_dir / "Cargo.toml"
    if not manifest_path.is_file():
        errors.append(f"{crate}: missing {manifest_path}")
        continue

    try:
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    except Exception as exc:
        errors.append(f"{crate}: failed to parse {manifest_path}: {exc}")
        continue

    pkg = manifest.get("package", {})
    if pkg.get("name") != crate:
        errors.append(f"{manifest_path}: package.name must be '{crate}', got {pkg.get('name')!r}")

    if pkg.get("publish") is not True:
        errors.append(f"{manifest_path}: package.publish must be true, got {pkg.get('publish')!r}")

    version = pkg.get("version")
    if not isinstance(version, str) or not SEMVER_RE.match(version):
        errors.append(
            f"{manifest_path}: package.version must match X.Y.Z or X.Y.Z-rc.N, got {version!r}"
        )

    if pkg.get("license") != "MIT OR Apache-2.0":
        errors.append(
            f"{manifest_path}: package.license must be 'MIT OR Apache-2.0', got {pkg.get('license')!r}"
        )

    if pkg.get("authors") != ["Wesley Yang"]:
        errors.append(
            f"{manifest_path}: package.authors must be ['Wesley Yang'], got {pkg.get('authors')!r}"
        )

    if pkg.get("homepage") != "https://flowie.org":
        errors.append(
            f"{manifest_path}: package.homepage must be 'https://flowie.org', got {pkg.get('homepage')!r}"
        )

    if pkg.get("repository") != "https://github.com/wesleyel/flowie":
        errors.append(
            f"{manifest_path}: package.repository must be 'https://github.com/wesleyel/flowie', got {pkg.get('repository')!r}"
        )

    desc = pkg.get("description")
    if not isinstance(desc, str) or not desc.strip():
        errors.append(f"{manifest_path}: package.description must be a non-empty string")

    if pkg.get("readme") != "README.md":
        errors.append(
            f"{manifest_path}: package.readme must be 'README.md', got {pkg.get('readme')!r}"
        )

    keywords = pkg.get("keywords")
    if (
        not isinstance(keywords, list)
        or not (1 <= len(keywords) <= 5)
        or not all(isinstance(k, str) and k.strip() for k in keywords)
    ):
        errors.append(f"{manifest_path}: package.keywords must contain 1..=5 non-empty strings")

    categories = pkg.get("categories")
    if (
        not isinstance(categories, list)
        or not (1 <= len(categories) <= 5)
        or not all(isinstance(c, str) and c.strip() for c in categories)
    ):
        errors.append(f"{manifest_path}: package.categories must contain 1..=5 non-empty strings")

    ws_dep = workspace_deps.get(crate)
    if not isinstance(ws_dep, dict):
        errors.append(f"Cargo.toml: [workspace.dependencies] missing inline table for '{crate}'")
    else:
        ws_ver = ws_dep.get("version")
        if ws_ver != version:
            errors.append(
                f"Cargo.toml: workspace.dependencies.{crate}.version ({ws_ver!r}) != {manifest_path} ({version!r})"
            )

    for rel in REQUIRED_FILES:
        file_path = crate_dir / rel
        if not file_path.is_file() or file_path.stat().st_size == 0:
            errors.append(f"{crate}: missing or empty {file_path}")

    changelog_path = crate_dir / "CHANGELOG.md"
    if isinstance(version, str) and changelog_path.is_file():
        changelog_text = changelog_path.read_text(encoding="utf-8")
        heading_re = re.compile(rf"^## \[{re.escape(version)}\](?:\s|$)")
        found = False
        body_lines = []
        for line in changelog_text.splitlines():
            if line.startswith("## ["):
                if found:
                    break
                if heading_re.match(line):
                    found = True
                    continue
            if found and not line.startswith("["):
                body_lines.append(line)
        if not found:
            errors.append(f"{changelog_path}: missing '## [{version}]' section")
        elif not "\n".join(body_lines).strip():
            errors.append(f"{changelog_path}: '## [{version}]' section must not be empty")

    proc = subprocess.run(
        ["cargo", "package", "--list", "--allow-dirty", "-p", crate],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip()
        errors.append(f"{crate}: cargo package --list failed: {detail}")
    else:
        packaged = {line.strip().replace("\\", "/") for line in proc.stdout.splitlines() if line.strip()}
        missing = [f for f in REQUIRED_PACKAGE_FILES if f not in packaged]
        if missing:
            errors.append(
                f"{crate}: cargo package --list missing required file(s): {', '.join(missing)}"
            )

if errors:
    for err in errors:
        print(f"check-crates: {err}", file=sys.stderr)
    sys.exit(1)

print(f"check-crates: manifest and package-list checks passed ({', '.join(crates)})")
PY

if [[ "$QUICK" -eq 1 ]]; then
  exit 0
fi

for crate in "${CRATES[@]}"; do
  echo "==> Checking crate: $crate"
  cargo clippy --locked -p "$crate" --no-default-features --all-targets -- -D warnings
  cargo clippy --locked -p "$crate" --all-features --all-targets -- -D warnings
  cargo test --locked -p "$crate" --no-default-features
  cargo test --locked -p "$crate" --all-features
  cargo test --doc --locked -p "$crate" --no-default-features
  cargo test --doc --locked -p "$crate" --all-features
  cargo check --locked -p "$crate" --no-default-features --target wasm32-unknown-unknown
  cargo check --locked -p "$crate" --all-features --target wasm32-unknown-unknown
  RUSTDOCFLAGS="-D warnings --cfg docsrs" cargo doc --locked --no-deps --all-features -p "$crate"
  cargo package --locked --allow-dirty -p "$crate"
done

echo "check-crates: all checks passed (${CRATES[*]})"
