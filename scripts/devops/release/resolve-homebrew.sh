#!/usr/bin/env bash
# Select stable and RC independently and fetch each exact checksum set.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
# shellcheck source=scripts/devops/release/require-release-tag.sh
source scripts/devops/release/require-release-tag.sh
gh api --paginate --slurp "repos/$GITHUB_REPOSITORY/releases" > "$RUNNER_TEMP/releases.json"
for lane in stable rc; do
  tag=$(python3 scripts/devops/release/channels.py latest "$lane" < "$RUNNER_TEMP/releases.json")
  if [[ -z "$tag" ]]; then
    continue
  fi
  mkdir -p "$RUNNER_TEMP/$lane"
  gh release download "$tag" --pattern "SHA256SUMS.txt" --dir "$RUNNER_TEMP/$lane"
  printf '%s=%s\n' "$lane" "${tag#v}" >> "$GITHUB_OUTPUT"
done
