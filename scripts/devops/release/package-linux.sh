#!/usr/bin/env bash
# Pin the AppImage build tool, then reuse the xtask packaging engine.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."

tool="${RUNNER_TEMP:?missing runner temp}/appimagetool"
curl --fail --location --retry 3 -o "$tool" \
  https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
printf '%s  %s\n' ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 "$tool" | sha256sum --check
chmod +x "$tool"
cargo build --release --locked --no-default-features -p flowie-app
APPIMAGETOOL="$tool" FLOWIE_VERSION="${FLOWIE_VERSION:?missing release version}" cargo xtask \
  package --platform linux-x64 --smoke-test target/release/flowie dist
