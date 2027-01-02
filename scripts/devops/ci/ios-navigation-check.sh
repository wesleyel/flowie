#!/usr/bin/env bash
# Actual app and UI tests on an Apple-silicon macOS runner with Xcode 26.
# No signing, App Store credentials, personal outline, device or publish steps.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || { echo "Apple-silicon macOS required" >&2; exit 1; }

root="$PWD"
out="${RUNNER_TEMP:?}/flowie-ios-navigation"
mkdir -p "$out"
xcodebuild -version
# Pinned public Tuist release and SHA-256 (the archive includes ProjectDescription.framework).
tuist_version=4.208.0
tuist_sha=e9e720972a82da9423c8b197b812bc08ed1607b0acc75c66eb25350843a3ee9b
curl -fsSL --retry 3 "https://github.com/tuist/tuist/releases/download/$tuist_version/tuist.zip" -o "$out/tuist.zip"
printf '%s  %s\n' "$tuist_sha" "$out/tuist.zip" | shasum -a 256 -c -
ditto -x -k "$out/tuist.zip" "$out/tuist"
"$out/tuist/tuist" version
sh scripts/apple/build-ios-ffi.sh

cd apple/FlowieApp
"$out/tuist/tuist" generate --no-open
xcodebuild -workspace Flowie.xcworkspace -list -json
xcrun simctl list devices available -j > "$out/devices.json"

# Run the real app on both families. XCTest records the actual screen for its UI tests;
# the exported gesture attachments contain the video and explicitly named screenshots.
# Keep full xcresult diagnostics separately on failure.
status=0
export_attachments() {
    local result="$1"
    if [[ -d "$result" ]]; then
        xcrun xcresulttool export attachments --path "$result" --output-path "${result%.xcresult}-attachments" ||
            echo "::warning::Attachment export failed; the original xcresult is retained."
    fi
}

for family in iPhone iPad; do
    read -r simulator boot_state < <(python3 "$root/scripts/devops/ci/select-ios-sim.py" "$family" < "$out/devices.json")
    if [[ "$boot_state" != booted ]]; then xcrun simctl boot "$simulator"; fi
    xcrun simctl bootstatus "$simulator" -b

    args=(-workspace Flowie.xcworkspace -scheme Flowie-NavigationTests
        -configuration Debug -destination "platform=iOS Simulator,id=$simulator"
        -derivedDataPath "$out/DerivedData" -parallel-testing-enabled NO CODE_SIGNING_ALLOWED=NO)
    xcodebuild "${args[@]}" build-for-testing

    if ! xcodebuild "${args[@]}" -resultBundlePath "$out/$family-gesture.xcresult" \
        -only-testing:ScreenshotTests/NavigationTests/testNativeBottomNavigationHoldAndScrub test-without-building; then
        status=1
    fi
    export_attachments "$out/$family-gesture.xcresult"

    if ! xcodebuild "${args[@]}" -resultBundlePath "$out/$family-navigation.xcresult"         -only-testing:ScreenshotTests/NavigationTests         -skip-testing:ScreenshotTests/NavigationTests/testNativeBottomNavigationHoldAndScrub test-without-building; then
        status=1
    fi
    xcrun simctl shutdown "$simulator"
done
exit "$status"
