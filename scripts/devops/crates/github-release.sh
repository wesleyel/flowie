#!/usr/bin/env bash
set -euo pipefail

if ! gh release view "$GITHUB_REF_NAME" >/dev/null 2>&1; then
  cargo xtask crate notes "$CRATE" "$VERSION" > "$RUNNER_TEMP/notes.md"
  flags=(
    --verify-tag
    --title "$CRATE $VERSION"
    --notes-file "$RUNNER_TEMP/notes.md"
    --latest=false
  )
  if [[ "$VERSION" == *-rc.* ]]; then
    flags+=(--prerelease)
  fi
  gh release create "$GITHUB_REF_NAME" "${flags[@]}"
fi
gh release view "$GITHUB_REF_NAME" --json url --jq .url >> "$GITHUB_STEP_SUMMARY"
