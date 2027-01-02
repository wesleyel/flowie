#!/usr/bin/env bash
# Only called in the protected Homebrew job. xtask also rejects rollback/RC in stable.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
# shellcheck source=scripts/devops/release/require-release-tag.sh
source scripts/devops/release/require-release-tag.sh
case "${1:-}" in
  stable) lane=stable; cask=flowie ;;
  rc) lane=rc; cask=flowie@rc ;;
  *) echo "Usage: update-homebrew.sh stable|rc" >&2; exit 2 ;;
esac
cargo xtask tap-update "${VERSION:?missing selected version}" "$RUNNER_TEMP/$lane/SHA256SUMS.txt" "$cask"
