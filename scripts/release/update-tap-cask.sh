#!/usr/bin/env bash
# Write a new version and per-architecture sha256s into a cask in $FLOWIE_TAP_REPO and push it.
# usage: FLOWIE_TAP_REPO=owner/homebrew-tap scripts/release/update-tap-cask.sh VERSION SHA256SUMS_FILE [CASK]
#   SHA256SUMS_FILE: SHA256SUMS.txt containing Flowie-VERSION-macos-arm64.dmg and Flowie-VERSION-macos-x64.dmg
#   CASK: defaults to flowie, which takes every release, release candidates included
# Needs FLOWIE_TAP_REPO (e.g. owner/homebrew-tap) and GH_TOKEN with contents:write on that tap.
set -euo pipefail

version=$1
sums_file=$2
cask=${3:-flowie}
tap_repo="${FLOWIE_TAP_REPO:-}"
[ -n "$tap_repo" ] || { echo "::error::FLOWIE_TAP_REPO is not set (expected owner/repo)"; exit 1; }
[ -f "$sums_file" ] || { echo "::error::checksum file not found: $sums_file"; exit 1; }
[ -n "${GH_TOKEN:-}" ] || { echo "::error::HOMEBREW_TAP_GITHUB_TOKEN is not set"; exit 1; }

sha_for() {
  awk -v file="$1" '($2 == file || $2 == "*" file) && $1 ~ /^[0-9a-fA-F]{64}$/ { print tolower($1); exit }' "$sums_file"
}

sha_arm64=$(sha_for "Flowie-$version-macos-arm64.dmg")
sha_x64=$(sha_for "Flowie-$version-macos-x64.dmg")
[[ $sha_arm64 =~ ^[0-9a-f]{64}$ ]] || { echo "::error::no arm64 sha256 in $sums_file"; exit 1; }
[[ $sha_x64 =~ ^[0-9a-f]{64}$ ]] || { echo "::error::no x64 sha256 in $sums_file"; exit 1; }

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
git clone --quiet --depth 1 "https://x-access-token:${GH_TOKEN}@github.com/${tap_repo}.git" "$dir"
file="$dir/Casks/$cask.rb"
[ -f "$file" ] || { echo "::error::${tap_repo} has no Casks/$cask.rb"; exit 1; }

python3 - "$file" "$version" "$sha_arm64" "$sha_x64" <<'PY'
import re
import sys
from pathlib import Path

path, version, sha_arm64, sha_x64 = sys.argv[1:5]
text = Path(path).read_text(encoding="utf-8")

arch_line = '  arch arm: "arm64", intel: "x64"'
if re.search(r'^  arch\b.*$', text, flags=re.M):
    text = re.sub(r'^  arch\b.*$', arch_line, text, count=1, flags=re.M)
else:
    text, n = re.subn(r'^(cask "[^"]+" do\n)', rf'\1{arch_line}\n\n', text, count=1, flags=re.M)
    assert n == 1, "missing cask header"

text, n = re.subn(r'^  version "[^"]*"', f'  version "{version}"', text, count=1, flags=re.M)
assert n == 1, "missing version stanza"

sha_block = f'  sha256 arm:   "{sha_arm64}",\n         intel: "{sha_x64}"'
text, n = re.subn(
    r'^  sha256 (?:arm:\s*"[0-9a-fA-F]{64}",\n\s+intel:\s*"[0-9a-fA-F]{64}"|"[0-9a-fA-F]{64}")',
    sha_block,
    text,
    count=1,
    flags=re.M,
)
assert n == 1, "missing sha256 stanza"

url_line = '  url "https://github.com/wesleyel/flowie/releases/download/v#{version}/Flowie-#{version}-macos-#{arch}.dmg"'
text, n = re.subn(r'^  url "[^"]*"', url_line, text, count=1, flags=re.M)
assert n == 1, "missing url stanza"

Path(path).write_text(text, encoding="utf-8")
PY

cd "$dir"
if git diff --quiet; then
  echo "$cask is already at $version ($sha_arm64 / $sha_x64)"
  exit 0
fi
git -c user.name="github-actions[bot]" \
    -c user.email="41898282+github-actions[bot]@users.noreply.github.com" \
    commit --quiet -am "$cask $version"
# Other repositories' release workflows push to the tap too: rebase and retry.
for _ in 1 2 3; do
  git push --quiet origin HEAD:main && { echo "pushed $cask $version"; exit 0; }
  git pull --quiet --rebase origin main
done
echo "::error::could not push $cask"
exit 1
