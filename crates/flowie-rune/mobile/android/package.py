"""Package a Flowie cdylib with the Kotlin activity shipped by the same Rune revision."""

from __future__ import annotations

import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile

HERE = Path(__file__).resolve().parent
ICON = HERE.parents[3] / "assets/icon.png"
ANDROID_API = "26"
EXE = ".exe" if os.name == "nt" else ""


def run(*command):
    subprocess.run([str(arg) for arg in command], check=True)


def build_host(tools, platform, kotlin, java, rune, stage):
    """Build resources and compile the official RuneActivity, input and accessibility bridge."""
    shutil.copytree(HERE / "res", stage / "res")
    art = stage / "res/mipmap-nodpi"
    art.mkdir(parents=True)
    shutil.copyfile(ICON, art / "ic_launcher.png")
    aapt = tools / f"aapt2{EXE}"
    run(aapt, "compile", "--dir", stage / "res", "-o", stage / "res.zip")
    run(aapt, "link", "-I", platform, "--manifest", HERE / "AndroidManifest.xml",
        "-o", stage / "base.apk", stage / "res.zip")

    sources = rune / "crates/rune/android/src/main/java/dev/rune"
    if not (sources / "RuneActivity.kt").is_file():
        raise SystemExit(f"Missing Rune Android host at {sources}")
    jvm = [java / f"bin/java{EXE}", "-Xmx1024m", f"-Djava.io.tmpdir={stage}"]
    run(*jvm, f"-Dkotlin.home={kotlin}", "-cp", kotlin / "lib/*",
        "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler", "-jvm-target", "11", "-cp", platform,
        "-d", stage / "classes.jar", HERE / "FlowieApplication.kt", *sorted(sources.glob("*.kt")))
    run(*jvm, "-cp", tools / "lib/d8.jar", "com.android.tools.r8.D8",
        "--lib", platform, "--min-api", ANDROID_API, "--output", stage,
        stage / "classes.jar", kotlin / "lib/kotlin-stdlib.jar")
    if not (stage / "classes.dex").exists():
        raise SystemExit("D8 produced no executable Android code")


def check_library(llvm, clang, rune, native, abi):
    with native.open("rb") as lib:
        header = lib.read(20)
    machine = {"arm64-v8a": 183, "x86_64": 62}[abi]
    if (len(header) != 20 or not header.startswith(b"\x7fELF\x02\x01")
            or struct.unpack_from("<HH", header, 16) != (3, machine)):
        raise SystemExit(f"{native} is not a 64-bit shared library for {abi}")
    readelf = llvm / f"llvm-readelf{EXE}"
    # APK zipalign and ELF load alignment are separate requirements on 16 KiB devices.
    segments = subprocess.check_output([readelf, "-lW", native], text=True)
    loads = [line.split() for line in segments.splitlines() if line.lstrip().startswith("LOAD ")]
    if not loads or any(int(load[-1], 0) < 16384 for load in loads):
        raise SystemExit(f"{native} needs 16 KiB LOAD alignment. Rebuild using NDK r28 or later.")
    run(sys.executable, rune / "scripts/check_android_so.py", "--so", native,
        "--clang", clang, "--nm", llvm / f"llvm-nm{EXE}", "--readelf", readelf,
        "--require-symbol", "JNI_OnLoad",
        "--require-symbol", "Java_org_flowie_rune_FlowieApplication_bindSystemTrust",
        "--max-tls-keys", "24")


def sign(tools, java, stage, out):
    # A local development key kept with build artifacts. Never read an existing system/app key.
    key = out / "flowie-rune-debug.p12"
    alias = "flowie-rune-debug"
    if not key.exists():
        run(java / f"bin/keytool{EXE}", "-genkeypair", "-storetype", "PKCS12", "-keystore", key,
            "-alias", alias, "-dname", "CN=Flowie Rune Debug", "-keyalg", "RSA", "-keysize", "2048",
            "-validity", "10000", "-storepass", "android", "-keypass", "android", "-noprompt")
    align = tools / f"zipalign{EXE}"
    signed = stage / "signed.apk"
    run(align, "-P", "16", "4", stage / "base.apk", stage / "aligned.apk")
    signer = [java / f"bin/java{EXE}", "-jar", tools / "lib/apksigner.jar"]
    run(*signer, "sign", "--ks", key, "--ks-key-alias", alias,
        "--ks-pass", "pass:android", "--out", signed, stage / "aligned.apk")
    run(*signer, "verify", "--verbose", signed)
    run(align, "-c", "-P", "16", "4", signed)
    return signed


def package(sdk, llvm, clang, kotlin, java, rune, native, out, abi, tools_version, api):
    tools = sdk / "build-tools" / tools_version
    platform = sdk / f"platforms/android-{api}/android.jar"
    check_library(llvm, clang, rune, native, abi)
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out, prefix="stage-") as folder:
        stage = Path(folder).resolve()
        build_host(tools, platform, kotlin, java, rune, stage)
        staged = stage / "libflowie_rune.so"
        # Keep the symbol-rich Cargo artifact for debugging. Only trim the packaged copy.
        run(llvm / f"llvm-strip{EXE}", "--strip-all", "-o", staged, native)
        with ZipFile(stage / "base.apk", "a") as apk:
            for dex in sorted(stage.glob("classes*.dex")):
                apk.write(dex, dex.name, ZIP_DEFLATED)
            apk.write(staged, f"lib/{abi}/{staged.name}", ZIP_STORED)
        signed = sign(tools, java, stage, out)
        apk = out / f"flowie-rune-{abi}.apk"
        signed.replace(apk)
        print(f"Built debug-signed APK: {apk}")
