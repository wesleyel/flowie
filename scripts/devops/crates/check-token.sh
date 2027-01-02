#!/usr/bin/env bash
set -euo pipefail
set +x # Never trace registry credentials.
if [[ -n "${CRATES_TOKEN:-}" || -n "${LEGACY_TOKEN:-}" ]]; then
  echo "has_secret=true" >> "$GITHUB_OUTPUT"
else
  echo "has_secret=false" >> "$GITHUB_OUTPUT"
fi
