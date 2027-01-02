#!/usr/bin/env bash
# The required CI Pass check must fail if any dependency did not succeed or skip.
set -euo pipefail
failed=0
for pair in \
  "lint:$RESULT_LINT" \
  "web:$RESULT_WEB" \
  "test-linux:$RESULT_LINUX" \
  "test-windows:$RESULT_WINDOWS" \
  "test-macos:$RESULT_MACOS"; do
  job="${pair%%:*}"
  result="${pair#*:}"
  echo "$job: $result"
  if [[ "$result" != success && "$result" != skipped ]]; then
    printf "::error::Job '%s' ended with status '%s'\n" "$job" "$result" >&2
    failed=1
  fi
done
exit "$failed"
