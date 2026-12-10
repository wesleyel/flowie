#!/usr/bin/env bash
# Package macOS Flowie binary slice(s) into a signed, notarized .dmg or universal .zip.
#
# Usage:
#   scripts/release/package-macos.sh --dmg <arm64|x64> [--smoke-test] <binary> [outdir]
#   scripts/release/package-macos.sh --universal-zip [--smoke-test] <arm64-binary> <x64-binary> [outdir]
#
# Environment:
#   FLOWIE_VERSION            Version used in output filename (defaults to workspace Cargo.toml version)
#   FLOWIE_MARKETING_VERSION  CFBundleShortVersionString (defaults to workspace Cargo.toml version)
#   FLOWIE_BUILD_NUMBER       CFBundleVersion (defaults to git commit count, or 1)
#   FLOWIE_SMOKE_TEST=1       Run mounted/unpacked bundle signature, MCP, and launch smoke tests
set -euo pipefail

usage() {
  cat >&2 <<'EOF'
Usage:
  scripts/release/package-macos.sh --dmg <arm64|x64> [--smoke-test] <binary> [outdir]
  scripts/release/package-macos.sh --universal-zip [--smoke-test] <arm64-binary> <x64-binary> [outdir]
EOF
  exit 1
}

MODE=""
ARCH=""
SMOKE_TEST="${FLOWIE_SMOKE_TEST:-0}"
ARGS=()

while [ $# -gt 0 ]; do
  case "$1" in
    --dmg)
      [ -z "$MODE" ] || usage
      [ $# -ge 2 ] || usage
      MODE="dmg"
      ARCH="$2"
      shift 2
      ;;
    --universal-zip)
      [ -z "$MODE" ] || usage
      MODE="universal-zip"
      shift
      ;;
    --smoke-test)
      SMOKE_TEST=1
      shift
      ;;
    -h|--help)
      usage
      ;;
    --)
      shift
      ARGS+=("$@")
      break
      ;;
    -*)
      echo "package-macos: unknown option: $1" >&2
      usage
      ;;
    *)
      ARGS+=("$1")
      shift
      ;;
  esac
done

[ -n "$MODE" ] || usage

abs_path() {
  local p="$1"
  local dir base
  dir="$(dirname "$p")"
  base="$(basename "$p")"
  [ -d "$dir" ] || { echo "package-macos: directory not found for $p" >&2; exit 1; }
  printf '%s/%s\n' "$(cd "$dir" && pwd)" "$base"
}

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
WORKDIR="$(mktemp -d "${RUNNER_TEMP:-/tmp}/flowie-package-macos.XXXXXX")"
SMOKE_MNT=""
SMOKE_PID=""

cleanup() {
  if [ -n "$SMOKE_PID" ]; then
    kill "$SMOKE_PID" 2>/dev/null || true
    wait "$SMOKE_PID" 2>/dev/null || true
  fi
  if [ -n "$SMOKE_MNT" ]; then
    hdiutil detach "$SMOKE_MNT" -force >/dev/null 2>&1 || true
  fi
  rm -rf "$WORKDIR"
}
trap cleanup EXIT

if [ "$MODE" = "dmg" ]; then
  [ ${#ARGS[@]} -ge 1 ] && [ ${#ARGS[@]} -le 2 ] || usage
  case "$ARCH" in
    arm64) EXPECTED_LIPO="arm64" ;;
    x64) EXPECTED_LIPO="x86_64" ;;
    *)
      echo "package-macos: unsupported --dmg arch '$ARCH' (expected arm64 or x64)" >&2
      exit 1
      ;;
  esac
  BIN_IN="$(abs_path "${ARGS[0]}")"
  OUTDIR_IN="${ARGS[1]:-dist}"
  [ -x "$BIN_IN" ] || { echo "package-macos: binary not executable: $BIN_IN" >&2; exit 1; }
  if command -v lipo >/dev/null 2>&1; then
    archs=$(lipo -archs "$BIN_IN")
    if ! grep -qw "$EXPECTED_LIPO" <<< "$archs"; then
      echo "package-macos: $BIN_IN missing $EXPECTED_LIPO architecture (found: $archs)" >&2
      exit 1
    fi
  fi
  BIN_TO_BUNDLE="$BIN_IN"
else
  [ ${#ARGS[@]} -ge 2 ] && [ ${#ARGS[@]} -le 3 ] || usage
  BIN_ARM64="$(abs_path "${ARGS[0]}")"
  BIN_X64="$(abs_path "${ARGS[1]}")"
  OUTDIR_IN="${ARGS[2]:-dist}"
  [ -x "$BIN_ARM64" ] || { echo "package-macos: arm64 binary not executable: $BIN_ARM64" >&2; exit 1; }
  [ -x "$BIN_X64" ] || { echo "package-macos: x64 binary not executable: $BIN_X64" >&2; exit 1; }
  BIN_TO_BUNDLE="$WORKDIR/flowie"
  lipo -create -output "$BIN_TO_BUNDLE" "$BIN_ARM64" "$BIN_X64"
  chmod +x "$BIN_TO_BUNDLE"
  archs=$(lipo -archs "$BIN_TO_BUNDLE")
  for req in arm64 x86_64; do
    if ! grep -qw "$req" <<< "$archs"; then
      echo "package-macos: universal binary missing $req slice (found: $archs)" >&2
      exit 1
    fi
  done
fi

mkdir -p "$OUTDIR_IN"
OUTDIR="$(cd "$OUTDIR_IN" && pwd)"

cd "$ROOT"

MARKETING_VERSION="${FLOWIE_MARKETING_VERSION:-$(cargo metadata --no-deps --format-version 1 \
  | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="flowie-app"))')}"
VERSION="${FLOWIE_VERSION:-$MARKETING_VERSION}"
BUILD_NUMBER="${FLOWIE_BUILD_NUMBER:-$(git rev-list --count HEAD 2>/dev/null || echo 1)}"

app=$(FLOWIE_VERSION="$MARKETING_VERSION" "$ROOT/scripts/release/bundle-macos.sh" "$BIN_TO_BUNDLE" Flowie flowie.spokey.cn "$WORKDIR/bundle")
plist="$app/Contents/Info.plist"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $BUILD_NUMBER" "$plist"
/usr/libexec/PlistBuddy -c "Add :LSApplicationCategoryType string public.app-category.productivity" "$plist"
/usr/libexec/PlistBuddy -c "Add :CFBundleLocalizations array" "$plist"
/usr/libexec/PlistBuddy -c "Add :CFBundleLocalizations:0 string en" "$plist"
/usr/libexec/PlistBuddy -c "Add :CFBundleLocalizations:1 string zh-Hans" "$plist"
plutil -lint "$plist" >/dev/null

if [ "$MODE" = "dmg" ]; then
  OUT_FILE="$OUTDIR/Flowie-$VERSION-macos-$ARCH.dmg"
else
  OUT_FILE="$OUTDIR/Flowie-$VERSION-macos.zip"
fi

"$ROOT/scripts/release/sign-macos.sh" "$app" "$OUT_FILE" >&2

if [ "$SMOKE_TEST" = "1" ]; then
  {
    smoke_dir="$WORKDIR/smoke"
    smoke_app="$smoke_dir/Flowie.app"
    mkdir -p "$smoke_dir"
    if [ "$MODE" = "dmg" ]; then
      SMOKE_MNT="$WORKDIR/smoke-mnt"
      mkdir -p "$SMOKE_MNT"
      hdiutil attach -nobrowse -readonly -noautoopen -mountpoint "$SMOKE_MNT" "$OUT_FILE" >/dev/null
      ditto "$SMOKE_MNT/Flowie.app" "$smoke_app"
      hdiutil detach "$SMOKE_MNT" >/dev/null
      SMOKE_MNT=""
    else
      ditto -x -k "$OUT_FILE" "$smoke_dir"
    fi

    codesign --verify --deep --strict "$smoke_app"
    executable="$smoke_app/Contents/MacOS/Flowie"
    python3 "$ROOT/scripts/ci/smoke-mcp.py" "$executable"
    export FLOWIE_DB="$WORKDIR/smoke.sqlite"
    "$executable" &
    SMOKE_PID=$!
    sleep 10
    kill -0 "$SMOKE_PID"
    test -s "$FLOWIE_DB"
    perl -e 'alarm 30; exec @ARGV' "$executable" --background
    kill -0 "$SMOKE_PID"
    kill "$SMOKE_PID" 2>/dev/null || true
    wait "$SMOKE_PID" 2>/dev/null || true
    SMOKE_PID=""
  } >&2
fi

echo "$OUT_FILE"
