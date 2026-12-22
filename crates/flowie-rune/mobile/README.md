# Flowie on Rune for Android, iPhone and iPad

Run these commands from the Flowie repository root with Python 3.10+, Rust and the
requested target installed. The builder uses the Rune checkout resolved by Cargo.lock
for both the Rust API and the native host. Set `--out` to use a dedicated build folder.
Check the packaging scripts with
`python3 -m unittest discover -s crates/flowie-rune/mobile`.

Both applications use the display name Flowie and the ID `org.flowie.rune`. This keeps
development installs separate from the existing Apple app. The SQLite outline lives
under `filesDir/data/org.flowie.rune` on Android and
`Library/Application Support/org.flowie.rune` on iOS. Uninstalling can erase these files.
Export notes before removing a test installation.

## Opening an item from another app

Android forwards `flowie://node/<UUID>` links to the existing Rune activity.
The standalone iPhone and iPad bundle declares the `flowie` scheme when built
with `ios --item-links`. Leave that flag off when another installed Flowie
client handles the same scheme. A custom `--info-plist` is merged in a temporary
copy before signing. For an embedded view, the containing app owns URL handling.
Only stored items from the open notebook are eligible.

## Android

Set the following environment variables to installation directories.

| Variable | Tool |
| --- | --- |
| `ANDROID_HOME` | SDK with platform 36 and build-tools 36.0.0 |
| `ANDROID_NDK_HOME` | NDK r28c or newer |
| `JAVA_HOME` | JDK 21 |
| `KOTLIN_HOME` | Kotlin command-line compiler 2.1.21, including its lib directory |

```sh
rustup target add aarch64-linux-android
python3 crates/flowie-rune/mobile/build.py android --release
```

The default APK targets 64-bit ARM devices running Android 8.0 or later.
For an x86-64 emulator, install `x86_64-linux-android` and pass `--abi x86_64`.
The APK and a local development key live in
`$CARGO_TARGET_DIR/mobile/<abi>` (normally `target/mobile/<abi>`).
Keep the key for upgrades to the same test installation. The password is the
standard Android debug password. Never distribute this key or use it for production.
`--release` optimizes the Rust code. APK signing always uses a local debug key.

To package a prebuilt cdylib offline, pass both `--native-lib /path/to/libflowie_rune.so`
and `--rune-source /path/to/rune`. Use the same Rune commit as the Rust build.
The builder checks the ABI, 16 KiB ELF and archive alignment, JNI entry point,
dynamic dependencies and signature. Rune checks its thread-local key budget on
unstripped inputs. The original native library retains its debugging symbols.

## iPhone and iPad

Use macOS with Xcode, the iOS SDK and a booted simulator. The standalone app requires
iOS 15 or later and uses Rune's UIApplication and scene delegates.

```sh
rustup target add aarch64-apple-ios-sim
python3 crates/flowie-rune/mobile/build.py ios --target sim -- --install
```

Omit `-- --install` to build only. On an Intel Mac use the `x86_64-apple-ios` Rust
target and `--target sim-x86_64`. For an unsigned device build use the following.

```sh
rustup target add aarch64-apple-ios
python3 crates/flowie-rune/mobile/build.py ios --target device --release
```

Output defaults to `target/mobile/<rust-target>/<profile>/Flowie.app`. Device
installation requires a matching signing identity and provisioning profile.
Arguments after `--` go to Rune's `scripts/ios-app`, including `--sign`,
`--provisioning-profile` and `--ipa`. Review the privacy manifest before distribution.

For embedding use `--staticlib` to produce `libflowie_rune.a` and `FlowieRune.h`.
Link the library with the pinned Rune checkout's `ios/RuneView` Swift package.
Import the header through the bridging header and construct
`RuneHostView(factory: flowie_rune_create_view)` on the main thread. The factory
returns a retained UIView that the wrapper transfers to ARC once.

## Device checks

- Open an item link with the app closed, then try a different link while it is
  running. Check that `?expand=all` affects one visit and that returning from
  the Android Recents screen does not reopen the link.
- Enter Chinese using Pinyin. Confirm a candidate with Return and check that it
  commits once. Press Return again to submit the completed line.
- Switch between a row, its note, page filtering and search. Rotate the screen with
  the keyboard visible and check the caret and controls remain reachable.
- Open a nested page and cancel a back swipe, then complete one. Verify that search,
  selection and drawers dismiss before changing pages. Check iPad split view.
- Background the app with unsaved edits, reopen it and check that committed text
  and the selected page survived.
