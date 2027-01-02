#!/usr/bin/env bash
# Compile the selected native architecture and use xtask's packaging/signing/smoke engine.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."

case "${FLOWIE_MACOS_TARGET:?missing macOS target}:${FLOWIE_MACOS_ARCH:?missing macOS arch}" in
  aarch64-apple-darwin:arm64|x86_64-apple-darwin:x64) ;;
  *) echo "Unexpected macOS target/architecture pair" >&2; exit 1 ;;
esac
cargo build --release --locked --no-default-features -p flowie-app --target "$FLOWIE_MACOS_TARGET"
cargo xtask package --platform "macos-$FLOWIE_MACOS_ARCH" --smoke-test \
  "target/$FLOWIE_MACOS_TARGET/release/flowie" dist
