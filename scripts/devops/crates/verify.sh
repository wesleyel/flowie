#!/usr/bin/env bash
set -euo pipefail

read -ra crates <<< "$TARGET_CRATES"
cargo xtask crate check "${crates[@]}"
