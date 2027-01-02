#!/usr/bin/env bash
# Install Chromium with its system dependencies, retrying transient failures.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../../web"
for attempt in 1 2 3; do
  if npx playwright install --with-deps chromium; then
    exit 0
  fi
  if [[ "$attempt" != 3 ]]; then
    sleep 10
  fi
done
exit 1
