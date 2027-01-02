#!/usr/bin/env bash
# Run only on a clean CI runner; no package submission or publication.
set -euo pipefail
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
: "${RUNNER_TEMP:?RUNNER_TEMP is required}" "${VERSION:?VERSION is required}" "${CHANNEL:?CHANNEL is required}"
python3 -B "$script_dir/distribution.py" context "$RUNNER_TEMP/distribution/report.json" --version "$VERSION" --channel "$CHANNEL"
tap=flowie-ci/distribution
brew tap-new --no-git "$tap"
taproot="$(brew --repository "$tap")"
mkdir -p "$taproot/Casks"
cp "$RUNNER_TEMP/distribution/homebrew/Casks/"*.rb "$taproot/Casks/"
for cask in "$taproot/Casks/"*.rb; do
  ruby -c "$cask"
  brew info --cask "$tap/$(basename "$cask" .rb)"
done
if [[ "$CHANNEL" == stable ]]; then
  token=flowie
else
  token=flowie@rc
fi
appdir="$RUNNER_TEMP/flowie-apps"
mkdir -p "$appdir"
# Homebrew verifies the exact architecture-specific hash from the attested sums.
brew install --cask --appdir="$appdir" "$tap/$token"
trap 'brew uninstall --cask "$tap/$token" || true' EXIT
codesign --verify --deep --strict "$appdir/Flowie.app"
python3 -B "$script_dir/distribution.py" smoke "$appdir/Flowie.app/Contents/MacOS/Flowie"
brew uninstall --cask "$tap/$token"
trap - EXIT
test ! -e "$appdir/Flowie.app"
