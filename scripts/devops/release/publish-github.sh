#!/usr/bin/env bash
# Publish the complete, already check-summed and attested artifact set from a draft.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
# shellcheck source=scripts/devops/release/require-release-tag.sh
source scripts/devops/release/require-release-tag.sh
if [[ "${VERSION:?missing release version}" != "${GITHUB_REF_NAME#v}" ]]; then
  echo "Package version does not match the release tag" >&2
  exit 1
fi

cargo xtask check-notes "$VERSION" --github > "$RUNNER_TEMP/notes.md"
prerelease=false
latest_flag=--latest=false
if [[ $(python3 scripts/devops/release/channels.py classify "$GITHUB_REF_NAME") == rc ]]; then
  prerelease=true
else
  latest=$(gh api --paginate --slurp "repos/$GITHUB_REPOSITORY/releases" \
    | python3 scripts/devops/release/channels.py latest stable --including "$GITHUB_REF_NAME")
  if [[ "$latest" == "$GITHUB_REF_NAME" ]]; then
    latest_flag=--latest
  fi
fi
if ! draft=$(gh release view "$GITHUB_REF_NAME" --json isDraft --jq .isDraft 2>/dev/null); then
  gh release create "$GITHUB_REF_NAME" --verify-tag --draft --title "Flowie $VERSION" \
    --notes-file "$RUNNER_TEMP/notes.md" --prerelease="$prerelease"
  draft=true
fi
# Published immutable releases are not modified by a rerun.
if [[ "$draft" == true ]]; then
  gh release upload "$GITHUB_REF_NAME" dist/Flowie-* dist/SHA256SUMS.txt --clobber
  gh release edit "$GITHUB_REF_NAME" --draft=false --prerelease="$prerelease" \
    --notes-file "$RUNNER_TEMP/notes.md" "$latest_flag"
fi
gh release view "$GITHUB_REF_NAME" --json url --jq .url >> "$GITHUB_STEP_SUMMARY"
