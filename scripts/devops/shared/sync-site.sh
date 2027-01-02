#!/usr/bin/env bash
set -euo pipefail
set +x # Never trace deploy-hook URLs or dispatch credentials.
if [ -n "${DEPLOY_HOOK:-}" ]; then
  if ! curl -fsSL -X POST "$DEPLOY_HOOK" >/dev/null 2>&1; then
    echo "::error::Cloudflare Pages deploy hook failed." >&2
    exit 1
  fi
fi
if [ -n "${DISPATCH_TOKEN:-}" ]; then
  if [[ ! "${FLOWIE_SITE_REPO:-}" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]; then
    echo "::error::Invalid companion site repository." >&2
    exit 1
  fi
  GH_TOKEN="$DISPATCH_TOKEN" gh api "repos/${FLOWIE_SITE_REPO}/dispatches" -f event_type=upstream-updated >/dev/null
fi
