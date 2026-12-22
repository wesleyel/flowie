#!/usr/bin/env python3
"""Build the shared Flowie Rune UI for Android or iOS from the Cargo-pinned Rune sources."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import sys
import tempfile

MOBILE = Path(__file__).resolve().parent
CRATE = MOBILE.parent
ROOT = CRATE.parents[1]
MANIFEST = CRATE / "Cargo.toml"
PACKAGE = "flowie-rune"
BINARY = "flowie-rune-desktop"
APP_ID = "org.flowie.rune"
ANDROID_TARGETS = {"arm64-v8a": "aarch64-linux-android", "x86_64": "x86_64-linux-android"}
IOS_TARGETS = {"sim": "aarch64-apple-ios-sim", "sim-x86_64": "x86_64-apple-ios", "device": "aarch64-apple-ios"}


def run(*command, **kwargs):
    subprocess.run([str(arg) for arg in command], check=True, **kwargs)


def locations(args, target):
    if args.rune_source is not None:
        # Useful to sign a prebuilt library on an offline host without Cargo.
        return args.rune_source.resolve(), Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--format-version", "1", "--locked",
        "--manifest-path", MANIFEST, "--filter-platform", target,
    ]))
    rune, = (pkg for pkg in metadata["packages"] if pkg["name"] == "rune")
    return Path(rune["manifest_path"]).parents[2], Path(metadata["target_directory"])


def required_dir(name):
    if not os.environ.get(name):
        raise SystemExit(f"Set {name} before packaging.")
    path = Path(os.environ[name]).resolve()
    if not path.is_dir():
        raise SystemExit(f"{name} is not a directory: {path}")
    return path


def android(args):
    from android.package import package

    target = ANDROID_TARGETS[args.abi]
    sdk = required_dir("ANDROID_HOME")
    ndk = required_dir("ANDROID_NDK_HOME")
    kotlin = required_dir("KOTLIN_HOME")
    java = required_dir("JAVA_HOME")
    rune, target_dir = locations(args, target)
    host_os = {"Windows": "windows", "Darwin": "darwin", "Linux": "linux"}[platform.system()]
    llvm = ndk / "toolchains/llvm/prebuilt" / f"{host_os}-x86_64" / "bin"
    ext = ".cmd" if os.name == "nt" else ""
    clang = llvm / f"{target}26-clang{ext}"
    if not clang.exists():
        raise SystemExit(f"Missing NDK compiler: {clang}")
    native = args.native_lib
    if native is None:
        suffix = target.replace("-", "_")
        prefix = f"CARGO_TARGET_{suffix.upper()}"
        env = os.environ.copy()
        env[f"CC_{suffix}"] = str(clang)
        env[f"CXX_{suffix}"] = str(llvm / f"{target}26-clang++{ext}")
        env[f"AR_{suffix}"] = str(llvm / ("llvm-ar.exe" if os.name == "nt" else "llvm-ar"))
        if os.name == "nt":
            # Avoid cmd.exe's 8191-character limit when linking the entire Rust application.
            env[f"{prefix}_LINKER"] = str(llvm / "clang.exe")
            env[f"{prefix}_RUSTFLAGS"] = f"-C link-arg=--target={target}26 -C link-arg=-Wl,-z,max-page-size=16384"
        else:
            env[f"{prefix}_LINKER"] = str(clang)
        profile = ["--release"] if args.release else []
        run("cargo", "build", "--locked", "--manifest-path", MANIFEST, "--lib", "--target", target, *profile, env=env)
        native = target_dir / target / ("release" if args.release else "debug") / "libflowie_rune.so"
    out = args.out or target_dir / "mobile" / args.abi
    package(sdk, llvm, clang, kotlin, java, rune, native, out, args.abi, args.build_tools, args.compile_sdk)


def ios_link_metadata(target, extra):
    """Keep the standalone Rune scene host and add the handler before signing."""
    # Only read settings affecting the bundle metadata. The original arguments
    # (including signing and device options) still go to the pinned host tool.
    options = argparse.ArgumentParser(add_help=False, allow_abbrev=False)
    options.add_argument("--info-plist", type=Path)
    options.add_argument("--name", default="Flowie")
    options.add_argument("--display-name", default="Flowie")
    options.add_argument("--bundle-id", default=APP_ID)
    options.add_argument("--version")
    options.add_argument("--build-number", default="1")
    options.add_argument("--deployment-target", default="15.0")
    args, _ = options.parse_known_args(extra)
    if args.info_plist:
        info = plistlib.loads(args.info_plist.read_bytes())
    else:
        version = args.version
        if not version:
            cargo = json.loads(subprocess.check_output([
                "cargo", "metadata", "--no-deps", "--format-version", "1",
                "--locked", "--manifest-path", MANIFEST,
            ]))
            version, = (p["version"] for p in cargo["packages"] if p["name"] == PACKAGE)
            version = version.split("-")[0].split("+")[0]
        orientation = ["UIInterfaceOrientation" + name for name in ("Portrait", "LandscapeLeft", "LandscapeRight")]
        info = {
            "CFBundleIdentifier": args.bundle_id,
            "CFBundleExecutable": BINARY,
            "CFBundleDevelopmentRegion": "en",
            "CFBundleLocalizations": ["en", "zh-Hans"],
            "CFBundleDisplayName": args.display_name,
            "CFBundleInfoDictionaryVersion": "6.0",
            "CFBundleName": args.name,
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": version,
            "CFBundleVersion": args.build_number,
            "CFBundleIconName": "AppIcon",
            "LSRequiresIPhoneOS": True,
            "MinimumOSVersion": args.deployment_target,
            "CADisableMinimumFrameDurationOnPhone": True,
            "UIApplicationSupportsIndirectInputEvents": True,
            "UIApplicationSceneManifest": {
                "UIApplicationSupportsMultipleScenes": False,
                "UISceneConfigurations": {"UIWindowSceneSessionRoleApplication": [{
                    "UISceneConfigurationName": "Default Configuration",
                    "UISceneDelegateClassName": "RuneIosSceneDelegate",
                }]},
            },
            "UIDeviceFamily": [1, 2],
            "UILaunchScreen": {},
            "UIRequiredDeviceCapabilities": ["metal"] if target == "sim-x86_64" else ["arm64", "metal"],
            "UISupportedInterfaceOrientations": orientation,
            "UISupportedInterfaceOrientations~ipad": [*orientation, "UIInterfaceOrientationPortraitUpsideDown"],
        }
    links = info.setdefault("CFBundleURLTypes", [])
    if not any("flowie" in entry.get("CFBundleURLSchemes", []) for entry in links):
        links.append({
            "CFBundleURLName": info["CFBundleIdentifier"] + ".node",
            "CFBundleTypeRole": "Viewer",
            "CFBundleURLSchemes": ["flowie"],
        })
    return info


def ios(args):
    if sys.platform != "darwin":
        raise SystemExit("Packaging Flowie for iOS requires macOS and Xcode.")
    target = IOS_TARGETS[args.target]
    rune, target_dir = locations(args, target)
    profile = "release" if args.release else "debug"
    flags = ["--release"] if args.release else []
    env = dict(os.environ, IPHONEOS_DEPLOYMENT_TARGET="15.0")
    common = ["--locked", "--manifest-path", MANIFEST, "--target", target, *flags]
    out = args.out or target_dir / "mobile" / target / profile
    out.mkdir(parents=True, exist_ok=True)
    if args.staticlib:
        run("cargo", "rustc", "--lib", "--crate-type", "staticlib", *common, env=env)
        shutil.copy2(target_dir / target / profile / "libflowie_rune.a", out)
        shutil.copy2(MOBILE / "ios/FlowieRune.h", out)
        print(f"Built UIKit embedding library in {out}")
        return

    # Use Rune's UIApplication/UIScene host and the checked-in Flowie app icon variants.
    run("cargo", "build", "--bin", BINARY, *common, env=env)
    command = [
        "bash", rune / "scripts/ios-app", "--manifest-path", MANIFEST, "--package", PACKAGE,
        "--bin", BINARY, "--binary", target_dir / target / profile / BINARY, "--name", "Flowie",
        "--display-name", "Flowie", "--bundle-id", APP_ID, "--target", args.target,
        "--icon", ROOT / "apple/FlowieApp/Resources/Assets.xcassets", "--out", out,
        *flags, *args.bundle_args,
    ]
    if not args.item_links:
        run(*command, env=env)
        return
    # Never post-edit a signed bundle or modify the caller's custom plist.
    with tempfile.TemporaryDirectory(prefix="flowie-links-") as tmp:
        plist = Path(tmp) / "Info.plist"
        plist.write_bytes(plistlib.dumps(ios_link_metadata(args.target, args.bundle_args)))
        if "--info-plist" in command:
            command[command.index("--info-plist") + 1] = plist
        else:
            command.extend(["--info-plist", plist])
        run(*command, env=env)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="platform", required=True)
    apk = sub.add_parser("android", help="Build a debug-signed APK")
    apk.add_argument("--abi", choices=ANDROID_TARGETS, default="arm64-v8a")
    apk.add_argument("--build-tools", default="36.0.0")
    apk.add_argument("--compile-sdk", type=int, default=36)
    apk.add_argument("--native-lib", type=Path, help="Package an already-built libflowie_rune.so")
    apple = sub.add_parser("ios", help="Build an iPhone/iPad .app or embedding library")
    apple.add_argument("--target", choices=IOS_TARGETS, default="sim")
    output = apple.add_mutually_exclusive_group()
    output.add_argument("--staticlib", action="store_true", help="Produce a static library for an existing UIKit host")
    output.add_argument("--item-links", action="store_true", help="Declare the standalone app as a handler for flowie: item links")
    for cmd in (apk, apple):
        cmd.add_argument("--release", action="store_true", help="Optimize Rust code, independent of signing")
        cmd.add_argument("--rune-source", type=Path, help="Pinned Rune checkout, default from cargo metadata")
        cmd.add_argument("--out", type=Path, help="Dedicated output directory")
    args, extras = parser.parse_known_args()
    if args.platform == "ios" and not args.staticlib and extras[:1] == ["--"]:
        args.bundle_args = extras[1:]
    elif extras:
        parser.error(f"unexpected arguments: {extras}")
    else:
        args.bundle_args = []
    try:
        (android if args.platform == "android" else ios)(args)
    except (OSError, plistlib.InvalidFileException, subprocess.CalledProcessError) as exc:
        raise SystemExit(str(exc)) from exc


if __name__ == "__main__":
    main()
