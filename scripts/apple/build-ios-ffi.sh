#!/bin/sh
# Build flowie-ffi for iOS devices and the iOS Simulator and package the static library as
# build/ios/FlowieFFI.xcframework, then generate its Swift bindings into apple/FlowieKit
# (FlowieFFI and its C module). The iOS app (apple/FlowieApp) links both. Needs Xcode.
set -eu
cd "$(dirname "$0")/../.."
targets="aarch64-apple-ios aarch64-apple-ios-sim"
# rusqlite's bundled SQLite and the Rust code target the app's minimum iOS.
export IPHONEOS_DEPLOYMENT_TARGET=26.0
rustup target add $targets >/dev/null
for target in $targets; do
    cargo build -p flowie-ffi --locked --release --target "$target"
done

out=build/ios
rm -rf "$out/FlowieFFI.xcframework"
mkdir -p "$out"
xcodebuild -create-xcframework \
    -library target/aarch64-apple-ios/release/libflowie_ffi.a \
    -library target/aarch64-apple-ios-sim/release/libflowie_ffi.a \
    -output "$out/FlowieFFI.xcframework"

scripts/apple/gen-ffi.sh target/aarch64-apple-ios-sim/release/libflowie_ffi.a "$out/bindings" --install-kit
echo "Built $out/FlowieFFI.xcframework"
