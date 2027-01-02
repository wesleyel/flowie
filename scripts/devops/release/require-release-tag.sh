#!/usr/bin/env bash
# Sourced by official publication operations; never authorize a PR, schedule or manual test.
if [[ "${GITHUB_EVENT_NAME:-}" != push || "${GITHUB_REF_TYPE:-}" != tag ]]; then
  echo "Official publication requires a tag push" >&2
  return 1
fi
if [[ "${GITHUB_REF:-}" != "refs/tags/${GITHUB_REF_NAME:-}" ]]; then
  echo "Mismatched release ref" >&2
  return 1
fi
python3 scripts/devops/release/channels.py classify "$GITHUB_REF_NAME" >/dev/null
