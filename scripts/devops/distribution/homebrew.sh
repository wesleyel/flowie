#!/usr/bin/env bash
# Run only on a clean CI runner; no package submission or publication.
set -euo pipefail
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
: "${RUNNER_TEMP:?RUNNER_TEMP is required}" "${VERSION:?VERSION is required}" "${CHANNEL:?CHANNEL is required}"
cask_dir="$RUNNER_TEMP/distribution/homebrew/Casks"
python3 -B "$script_dir/distribution.py" context "$RUNNER_TEMP/distribution/report.json" --version "$VERSION" --channel "$CHANNEL" --homebrew-casks "$cask_dir"
tap=flowie-ci/distribution
case "$CHANNEL" in
  stable) tokens=(flowie flowie@rc); token=flowie ;;
  rc) tokens=(flowie@rc); token=flowie@rc ;;
  *) echo "Unexpected Homebrew release channel" >&2; exit 1 ;;
esac

# Homebrew's trust command is not present in all older versions. Detect the
# command itself; a failed listing or failed trust grant is a CI failure.
brew_commands="$(brew commands --quiet)"
can_trust=false
if grep -Eq '(^|[[:space:]])trust($|[[:space:]])' <<< "$brew_commands"; then
  can_trust=true
fi
installed=false
cleanup() {
  if [[ "$installed" == true ]]; then
    brew uninstall --cask "$tap/$token" || true
  fi
  if [[ "$can_trust" == true ]]; then
    for item in "${tokens[@]}"; do
      brew untrust --cask "$tap/$item" || true
    done
  fi
}
brew tap-new --no-git "$tap"
taproot="$(brew --repository "$tap")"
mkdir -p "$taproot/Casks"
for item in "${tokens[@]}"; do
  cask="$taproot/Casks/$item.rb"
  cp "$cask_dir/$item.rb" "$cask"
  ruby -c "$cask"
done
trap cleanup EXIT
# Trust only the verified, syntax-checked casks here, not the entire tap.
if [[ "$can_trust" == true ]]; then
  for item in "${tokens[@]}"; do
    brew trust --cask "$tap/$item"
  done
fi
for item in "${tokens[@]}"; do
  brew info --cask "$tap/$item"
done
appdir="$RUNNER_TEMP/flowie-apps"
mkdir -p "$appdir"
# Homebrew verifies the exact architecture-specific hash from the attested sums.
brew install --cask --appdir="$appdir" "$tap/$token"
installed=true
codesign --verify --deep --strict "$appdir/Flowie.app"
python3 -B "$script_dir/distribution.py" smoke "$appdir/Flowie.app/Contents/MacOS/Flowie"
brew uninstall --cask "$tap/$token"
installed=false
test ! -e "$appdir/Flowie.app"
