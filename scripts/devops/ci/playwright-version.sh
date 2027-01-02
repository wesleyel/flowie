#!/usr/bin/env bash
# Resolve the exact locked Playwright version used to key the browser cache.
set -euo pipefail
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
lockfile="${1:-$repo_root/web/package-lock.json}"
version=$(node -p 'JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).packages?.["node_modules/@playwright/test"]?.version ?? ""' "$lockfile")
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.-]+)*$ ]]; then
  echo "::error::Could not resolve @playwright/test version from $lockfile" >&2
  exit 1
fi
printf 'version=%s\n' "$version" >> "${GITHUB_OUTPUT:?GITHUB_OUTPUT is required}"
