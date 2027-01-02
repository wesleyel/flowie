#!/usr/bin/env bash
# Keep Apple FFI lint and tests paired, independently of desktop GPUI tests.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
cargo clippy --locked -p flowie-ffi --lib --tests -- -D warnings
cargo nextest run --no-fail-fast --locked -p flowie-ffi
