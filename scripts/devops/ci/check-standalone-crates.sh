#!/usr/bin/env bash
# Test both feature extremes and documentation for independently published crates.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
crates=(-p midrank -p mathglyph -p outlinemd -p scrollmap -p treeloom)
cargo nextest run --no-fail-fast --locked "${crates[@]}" --no-default-features
cargo nextest run --no-fail-fast --locked "${crates[@]}" --all-features
cargo test --doc --locked "${crates[@]}" --all-features
