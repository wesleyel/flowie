#!/usr/bin/env bash
set -euo pipefail
set +x # Never trace registry credentials.
if [[ -n "${CRATES_TOKEN:-}" ]]; then
  token="$CRATES_TOKEN"
elif [[ -n "${LEGACY_TOKEN:-}" ]]; then
  token="$LEGACY_TOKEN"
elif [[ -n "${OIDC_TOKEN:-}" ]]; then
  token="$OIDC_TOKEN"
else
  echo "::error::Neither CRATES_IO_TOKEN / CARGO_REGISTRY_TOKEN secret nor crates.io OIDC Trusted Publishing is configured for $CRATE." >&2
  exit 1
fi
CARGO_REGISTRY_TOKEN="$token" cargo publish --locked -p "$CRATE"
