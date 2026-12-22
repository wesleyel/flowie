#!/usr/bin/env python3
"""Stage a local Flowie Rune app bundle or Linux desktop launcher using Python 3.11+."""

import argparse
import json
import os
from pathlib import Path
import plistlib
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib

CRATE = Path(__file__).resolve().parents[1]
ROOT = CRATE.parents[1]
MANIFEST = CRATE / "Cargo.toml"
BINARY = tomllib.loads(MANIFEST.read_text("utf-8"))["package"]["default-run"]
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["version"]
APP_ID = "org.flowie.rune"
DESKTOP = APP_ID + ".desktop"
MIN_MACOS = "13.0"
TARGETS = {
    "macos": ("aarch64-apple-darwin", "x86_64-apple-darwin"),
    "linux": ("aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"),
}


def cargo_binary(args):
    cmd = ["cargo", "build", "--locked", "--manifest-path", str(MANIFEST),
           "--bin", BINARY, "--message-format=json-render-diagnostics"]
    if args.release:
        cmd.append("--release")
    if args.target:
        cmd.extend(["--target", args.target])
    env = os.environ.copy()
    if args.platform == "macos":
        env["MACOSX_DEPLOYMENT_TARGET"] = MIN_MACOS
    # Cargo reports the actual executable path even with custom profiles or target directories.
    for record in subprocess.check_output(cmd, env=env).splitlines():
        artifact = json.loads(record)
        if (artifact["reason"] == "compiler-artifact" and artifact["target"]["name"] == BINARY
                and artifact.get("executable")):
            return Path(artifact["executable"])
    raise ValueError(f"Cargo did not produce {BINARY}")


def check_binary(path, platform, target):
    with path.open("rb") as f:
        header = f.read(64)
    arch = None
    if len(header) == 64 and platform == "macos" and header.startswith(b"\xcf\xfa\xed\xfe"):
        cpu, _, kind = struct.unpack_from("<III", header, 4)
        if kind == 2:  # MH_EXECUTE
            arch = {0x0100000C: "aarch64", 0x01000007: "x86_64"}.get(cpu)
    elif len(header) == 64 and platform == "linux" and header.startswith(b"\x7fELF\x02\x01"):
        kind, machine, _, entry = struct.unpack_from("<HHIQ", header, 16)
        if kind in (2, 3) and entry:  # ET_EXEC or PIE, excluding ordinary shared libraries
            arch = {183: "aarch64", 62: "x86_64"}.get(machine)
    if not arch or (target and not target.startswith(arch + "-")):
        raise ValueError(f"Expected a 64-bit executable for {target or platform} at {path}")


def copy_executable(source, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, path)
    path.chmod(0o755)


def macos(binary, stage, identity, item_links=False):
    contents = stage / "Contents"
    copy_executable(binary, contents / "MacOS" / BINARY)
    (contents / "Resources").mkdir()
    shutil.copyfile(ROOT / "assets/AppIcon.icns", contents / "Resources/AppIcon.icns")
    version = VERSION.split("-")[0].split("+")[0]
    info = {
        "CFBundleIdentifier": APP_ID,
        "CFBundleName": "Flowie",
        "CFBundleDisplayName": "Flowie",
        "CFBundleExecutable": BINARY,
        "CFBundleIconFile": "AppIcon.icns",
        "CFBundlePackageType": "APPL",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": ["en", "zh-Hans"],
        "LSMinimumSystemVersion": MIN_MACOS,
        "LSApplicationCategoryType": "public.app-category.productivity",
        "NSHighResolutionCapable": True,
        "FlowieRuneLocalPackage": True,
    }
    if item_links:
        info["CFBundleURLTypes"] = [{
            "CFBundleURLName": APP_ID + ".node",
            "CFBundleTypeRole": "Viewer",
            "CFBundleURLSchemes": ["flowie"],
        }]
    plist = contents / "Info.plist"
    plist.write_bytes(plistlib.dumps(info))
    if sys.platform == "darwin":
        subprocess.run(["plutil", "-lint", plist], check=True)
    if identity:
        subprocess.run(["codesign", "--force", "--sign", identity, stage], check=True)
        subprocess.run(["codesign", "--verify", "--strict", stage], check=True)


def desktop_entry(destination, item_links=False):
    # The desktop file parser unescapes strings before it parses the quoted Exec argument.
    path = str(destination / BINARY)
    if "=" in path or any(c in path for c in "\n\r\t"):
        raise ValueError("Choose an output path without '=', tabs or line breaks.")
    escaped = "".join("\\" + c if c in '"$`\\' else c for c in path)
    command = escaped.replace("\\", "\\\\").replace("%", "%%")
    icon = str(destination / "icon.png").replace("\\", "\\\\")
    url_arg = " %u" if item_links else ""
    handler = "MimeType=x-scheme-handler/flowie;\n" if item_links else ""
    return f"""[Desktop Entry]
Type=Application
Name=Flowie
GenericName=Outliner
GenericName[zh_CN]=大纲笔记
Comment=Capture ideas and organize them in an outline
Comment[zh_CN]=快速记录想法，用大纲整理笔记
Exec="{command}"{url_arg}
{handler}Icon={icon}
Terminal=false
Categories=Office;
Keywords=outline;notes;bullets;journal;
Keywords[zh_CN]=大纲;笔记;列表;日记;
StartupWMClass={APP_ID}
X-Flowie-Rune-LocalPackage=true
"""


def linux(binary, stage, destination, item_links=False):
    copy_executable(binary, stage / BINARY)
    shutil.copyfile(ROOT / "assets/icon.png", stage / "icon.png")
    launcher = stage / DESKTOP
    launcher.write_text(desktop_entry(destination, item_links), encoding="utf-8", newline="\n")
    launcher.chmod(0o755)
    if validator := shutil.which("desktop-file-validate"):
        subprocess.run([validator, launcher], check=True)


def previous_package(path, platform):
    if path.is_symlink() or not path.is_dir():
        return False
    if platform == "macos":
        info = plistlib.loads((path / "Contents/Info.plist").read_bytes())
        return info.get("CFBundleIdentifier") == APP_ID and info.get("FlowieRuneLocalPackage") is True
    launcher = path / DESKTOP
    return (launcher.is_file() and "X-Flowie-Rune-LocalPackage=true" in launcher.read_text("utf-8").splitlines()
            and {file.name for file in path.iterdir()} == {BINARY, DESKTOP, "icon.png"})


def package(args):
    profile = "release" if args.release else "debug"
    target_dir = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    out = (args.out or target_dir / "desktop" / (args.target or args.platform) / profile).resolve()
    destination = out / ("Flowie.app" if args.platform == "macos" else "Flowie")
    if (destination.exists() or destination.is_symlink()) and not previous_package(destination, args.platform):
        raise ValueError(f"Choose another output directory to preserve {destination}")
    binary = args.binary or cargo_binary(args)
    check_binary(binary, args.platform, args.target)
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".flowie-", dir=out) as tmp:
        stage = Path(tmp) / destination.name
        if args.platform == "macos":
            macos(binary, stage, args.sign, args.item_links)
        else:
            linux(binary, stage, destination, args.item_links)
        previous = Path(tmp) / "previous"
        if destination.exists():
            destination.rename(previous)
        try:
            stage.rename(destination)
        except OSError:
            if previous.exists():
                previous.rename(destination)
            raise
    return destination if args.platform == "macos" else destination / DESKTOP


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=TARGETS)
    parser.add_argument("--out", type=Path, help="Build directory for the local application")
    parser.add_argument("--target", help="Explicit Rust target triple for the requested platform")
    parser.add_argument("--release", action="store_true", help="Build the optimized Cargo profile")
    parser.add_argument("--binary", type=Path, help="Package an existing single-architecture executable")
    parser.add_argument("--sign", help="Optional macOS codesign identity, use '-' for ad hoc signing")
    parser.add_argument("--item-links", action="store_true", help="Declare this package as a handler for flowie: item links")
    args = parser.parse_args()
    if args.target and args.target not in TARGETS[args.platform]:
        parser.error(f"Choose --target from {', '.join(TARGETS[args.platform])}")
    if args.sign and (args.platform != "macos" or sys.platform != "darwin"):
        parser.error("--sign requires a macOS host and a macOS bundle")
    if not args.binary and sys.platform != {"macos": "darwin", "linux": "linux"}[args.platform]:
        parser.error("Use a native build host or supply an existing executable with --binary.")
    try:
        print(package(args))
    except (OSError, ValueError, plistlib.InvalidFileException, subprocess.CalledProcessError) as exc:
        raise SystemExit(str(exc)) from exc


if __name__ == "__main__":
    main()
