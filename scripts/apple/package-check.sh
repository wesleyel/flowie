#!/bin/sh
# Build flowie-ffi, generate its Swift bindings into apple/FlowieKit, build the package and
# run its checks: CloudKit's record round trip (no iCloud needed) and the SwiftUI layer's store.
# macOS with the Swift toolchain only (the Command Line Tools are enough).
set -eu
cd "$(dirname "$0")/../.."
pkg=apple/FlowieKit
cargo build -p flowie-ffi --locked
scripts/apple/gen-ffi.sh "$PWD/target/debug/libflowie_ffi.dylib" "${TMPDIR:-/tmp}/flowie-ffi-bindings" --install-kit
(cd "$pkg" && swift build -Xlinker -L"$PWD/../../target/debug")
DYLD_LIBRARY_PATH=target/debug "$pkg/.build/debug/cloudkit-check"
DYLD_LIBRARY_PATH=target/debug "$pkg/.build/debug/ui-check"
