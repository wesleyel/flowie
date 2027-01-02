#!/usr/bin/env bash
set -euo pipefail

if ! gh release view web-preview -R "$GITHUB_REPOSITORY" >/dev/null 2>&1; then
  gh release create web-preview "${RUNNER_TEMP}/flowie-web-dist.tar.gz" \
    -R "$GITHUB_REPOSITORY" \
    --prerelease --latest=false \
    --title "Browser Preview Bundle (rolling)" \
    --notes "Prebuilt web/dist bundle consumed by https://flowie.org/app/."
else
  gh release upload web-preview "${RUNNER_TEMP}/flowie-web-dist.tar.gz" \
    -R "$GITHUB_REPOSITORY" --clobber
fi
