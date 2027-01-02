#!/usr/bin/env bash
# Resolve the package version and write the release job outputs. No publication.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."

marketing=$(cargo xtask check-notes --print-version)
build_number=$(git rev-list --count HEAD)
release=false
nightly=false

if [[ "$GITHUB_REF_TYPE" == tag ]]; then
  version=${GITHUB_REF_NAME#v}
  python3 scripts/devops/release/channels.py classify "$GITHUB_REF_NAME"
  cargo xtask check-notes "$version" >/dev/null
  cargo xtask check-formats "$version"
else
  cargo xtask check-formats
fi

if [[ "$GITHUB_EVENT_NAME" == push ]]; then
  if [[ "$GITHUB_REF_TYPE" != tag ]]; then
    echo "::error::Desktop releases must use a version tag" >&2
    exit 1
  fi
  release=true
elif [[ "${NIGHTLY_REQUESTED:-false}" == true ]]; then
  if [[ "$GITHUB_REF" != refs/heads/main ]]; then
    echo "::error::Nightly staging must use main" >&2
    exit 1
  fi
  version=$(python3 scripts/devops/release/nightly_stage.py version "$marketing" "$GITHUB_RUN_NUMBER" "$GITHUB_RUN_ATTEMPT")
  nightly=true
else
  version="$marketing-test.${GITHUB_SHA:0:8}"
fi

{
  printf 'marketing=%s\n' "$marketing"
  printf 'build_number=%s\n' "$build_number"
  printf 'release=%s\n' "$release"
  printf 'nightly=%s\n' "$nightly"
  printf 'version=%s\n' "$version"
} >> "$GITHUB_OUTPUT"
