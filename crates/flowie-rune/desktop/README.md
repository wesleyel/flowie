# Local desktop packages

Run from the repository root using Python 3.11+, Cargo and a native build host.
The script builds the `flowie-rune-desktop` binary against Cargo.lock. It stages
Flowie under the chosen output directory and leaves system installation to you.
The application ID is `org.flowie.rune`. The Rune build has a separate data
directory by default. Use `FLOWIE_RUNE_DB` to choose a dedicated notebook.
The GPUI variable `FLOWIE_DB` is intentionally ignored.

Add `--item-links` when packaging if this build should handle `flowie:` URLs.
This adds a URL declaration to the macOS bundle or the Linux desktop entry.
The default package omits that declaration so it can coexist with GPUI.
The script never changes the system's default handler. To test directly,
pass a quoted `flowie://node/<UUID>?expand=none` argument to the executable
when opening the notebook that contains the item.

## macOS

Install the Xcode command line tools. The bundle targets macOS 13+ and uses
`assets/AppIcon.icns`.

```sh
python3 crates/flowie-rune/desktop/build.py macos --release --out target/rune-mac
open target/rune-mac/Flowie.app
```

Signing is optional. Add `--sign -` for ad hoc signing or `--sign "Your Identity"`
for an existing local identity. A requested signature must verify. This script
does not notarize the app.

## Linux

Use a C/C++ build toolchain, pkg-config, Wayland and xkbcommon development
headers, and a working Vulkan driver. Rune's Ubuntu CI uses `libwayland-dev`,
`libxkbcommon-dev`, `libvulkan1` and `mesa-vulkan-drivers`.

```sh
python3 crates/flowie-rune/desktop/build.py linux --release --out target/rune-linux
gio launch target/rune-linux/Flowie/org.flowie.rune.desktop
```

The launcher references the executable and the original `assets/icon.png` copy
using absolute paths. Rebuild in the destination folder if you move the package.
If GIO is unavailable, run `target/rune-linux/Flowie/flowie-rune-desktop` directly.
The packager runs `desktop-file-validate` when installed.

## Options and checks

- Omit `--release` for a debug build. Use `--target` for a configured x86-64 or ARM64 Rust target.
- Pass `--binary PATH` to stage an existing single-architecture executable without Cargo.
- Use `--help` for the full command line. With no `--out`, packages go under the Cargo target directory in `desktop/<platform or target>/<profile>`.
- Run `python3 -m unittest discover -s crates/flowie-rune/desktop` for packaging tests. They use executable header fixtures and leave application data untouched.
