#!/usr/bin/env python3
"""Validate the existing desktop release and render non-publishing distribution candidates."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import stat
import struct
import subprocess
import sys
import tempfile
import tarfile
import zipfile
from pathlib import Path

# Use the same classifier as desktop and Docker release workflows.
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
try:
    from channels import channel as release_channel, release_key
finally:
    sys.path.pop(0)

REPO = "wesleyel/flowie"
SUFFIXES = (
    "macos-arm64.dmg", "macos-x64.dmg", "windows-x64-setup.exe",
    "windows-x64.zip", "linux-x86_64.tar.gz", "linux-x86_64.AppImage",
)
SUMS = "SHA256SUMS.txt"
APP_ID = "flowie.spokey.cn"
# The existing Inno AppId is a Windows upgrade identity; do not change it.
PRODUCT_CODE = "{69D14BEE-EAFF-4FE4-B125-071922C2D90F}_is1"


def version_of(tag: str) -> str:
    if len(tag) > 100:
        raise ValueError("expected vX.Y.Z or vX.Y.Z-rc.N (not a nightly or beta)")
    key = release_key(tag)
    # Existing distribution policy requires a positive release-candidate number.
    if not key[3] and key[4] == 0:
        raise ValueError("expected a positive RC number")
    return tag[1:]


def filenames(tag: str) -> list[str]:
    version = version_of(tag)
    return [f"Flowie-{version}-{suffix}" for suffix in SUFFIXES]


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for block in iter(lambda: file.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def parse_sums(tag: str, content: str) -> dict[str, str]:
    expected = set(filenames(tag))
    result = {}
    for line in content.splitlines():
        match = re.fullmatch(r"([a-fA-F0-9]{64}) [ *]([^\s]+)", line)
        if not match:
            raise ValueError("malformed SHA256SUMS.txt")
        digest, filename = match.groups()
        if filename not in expected or filename in result:
            raise ValueError(f"unexpected or duplicate checksum entry: {filename!r}")
        result[filename] = digest.lower()
    if set(result) != expected:
        raise ValueError(f"missing checksums: {sorted(expected - set(result))}")
    return result


def invoke(*args: str) -> str:
    return subprocess.check_output(args, text=True).strip()


def release_metadata(tag: str, release: dict) -> dict[str, dict]:
    expected = set(filenames(tag)) | {SUMS}
    if (
        release.get("tag_name") != tag
        or release.get("draft") is not False
        or release.get("immutable") is not True
        or release.get("prerelease") is not (release_channel(tag) == "rc")
    ):
        raise ValueError("expected an immutable published release matching the requested channel")
    assets = {}
    for asset in release["assets"]:
        name = asset.get("name")
        if name not in expected or name in assets:
            raise ValueError(f"unexpected or duplicate asset: {name!r}")
        if asset.get("state") != "uploaded" or not isinstance(asset.get("size"), int) or asset["size"] <= 0:
            raise ValueError(f"invalid asset metadata: {name}")
        if not re.fullmatch(r"sha256:[a-f0-9]{64}", asset.get("digest") or ""):
            raise ValueError(f"missing GitHub asset digest: {name}")
        assets[name] = asset
    if set(assets) != expected:
        raise ValueError(f"missing release assets: {sorted(expected - set(assets))}")
    return assets


def verify_local_asset(path: Path, asset: dict) -> None:
    if not path.is_file() or path.is_symlink() or path.stat().st_size != asset["size"]:
        raise ValueError(f"missing or wrong size: {path.name}")
    if "sha256:" + sha256(path) != asset["digest"]:
        raise ValueError(f"GitHub asset digest mismatch: {path.name}")


def download_release(tag: str, directory: Path) -> dict[str, str]:
    """Read only the exact public release; attest every asset before inspecting/executing it."""
    version_of(tag)
    metadata = release_metadata(tag, json.loads(invoke(
        "gh", "api", f"repos/{REPO}/releases/tags/{tag}",
    )))
    directory.mkdir(parents=True, exist_ok=False)
    names = filenames(tag) + [SUMS]
    command = ["gh", "release", "download", tag, "--repo", REPO, "--dir", str(directory)]
    for name in names:
        command += ["--pattern", name]
    subprocess.run(command, check=True)
    for name in names:
        path = directory / name
        verify_local_asset(path, metadata[name])
        subprocess.run([
            "gh", "attestation", "verify", str(path),
            "--repo", REPO, "--signer-workflow", f"{REPO}/.github/workflows/release.yml",
            "--source-ref", f"refs/tags/{tag}", "--deny-self-hosted-runners",
        ], check=True)
    sums = parse_sums(tag, (directory / SUMS).read_text(encoding="utf-8"))
    check_bytes(tag, directory, sums)
    return sums


def check_bytes(tag: str, directory: Path, sums: dict[str, str]) -> None:
    for name in filenames(tag):
        path = directory / name
        if not path.is_file() or path.is_symlink() or path.stat().st_size <= 0 or sha256(path) != sums[name]:
            raise ValueError(f"checksum mismatch or missing file: {name}")


def safe_member(name: str, root: str, seen: set[str]) -> str:
    # Never accept absolute paths, alternate Windows separators, drive/ADS
    # paths, traversal, or duplicate names (including case aliases).
    parts = name.rstrip("/").split("/")
    if not parts or parts[0] != root or any(p in {"", ".", ".."} or ":" in p or "\\" in p for p in parts):
        raise ValueError(f"unexpected archive path: {name!r}")
    normalized = "/".join(parts)
    key = normalized.casefold()
    if key in seen:
        raise ValueError(f"duplicate archive path: {name!r}")
    seen.add(key)
    return normalized


def check_pe(header: bytes, *, x64: bool = False) -> None:
    if len(header) < 64 or header[:2] != b"MZ":
        raise ValueError("missing PE DOS signature")
    offset = struct.unpack_from("<I", header, 0x3C)[0]
    if len(header) < offset + 6 or header[offset:offset+4] != b"PE\0\0":
        raise ValueError("missing PE signature")
    if x64 and header[offset+4:offset+6] != b"\x64\x86":
        raise ValueError("expected an x64 PE payload")


def check_elf(header: bytes, *, appimage: bool = False) -> None:
    if len(header) < 20 or header[:6] != b"\x7fELF\x02\x01" or header[18:20] != b"\x3e\x00":
        raise ValueError("expected little-endian Linux x86_64 ELF")
    if appimage and header[8:11] != b"AI\x02":
        raise ValueError("expected a Type 2 AppImage")


def check_zip(path: Path) -> None:
    seen = set()
    files = set()
    with zipfile.ZipFile(path) as archive:
        for entry in archive.infolist():
            name = safe_member(entry.filename, "Flowie", seen)
            if stat.S_ISLNK(entry.external_attr >> 16):
                raise ValueError(f"symlink in Windows ZIP: {name}")
            if not entry.is_dir():
                files.add(name)
        if files != {"Flowie/Flowie.exe", "Flowie/LICENSE"}:
            raise ValueError("unexpected Windows portable ZIP layout")
        with archive.open("Flowie/Flowie.exe") as binary:
            check_pe(binary.read(65536), x64=True)
        if archive.getinfo("Flowie/LICENSE").file_size == 0:
            raise ValueError("missing Windows LICENSE")


def check_tar(path: Path, version: str) -> None:
    root = f"Flowie-{version}-linux-x86_64"
    executable = f"{root}/bin/flowie"
    required = {
        executable, f"{root}/share/applications/{APP_ID}.desktop",
        f"{root}/share/mime/packages/{APP_ID}.xml",
        f"{root}/share/icons/hicolor/256x256/apps/{APP_ID}.png",
        f"{root}/share/doc/flowie/LICENSE",
    }
    seen, files = set(), set()
    with tarfile.open(path, "r:gz") as archive:
        for entry in archive:
            name = safe_member(entry.name, root, seen)
            if entry.isdir():
                continue
            if not entry.isfile() or entry.size == 0 or entry.mode & 0o7000:
                raise ValueError(f"unsafe or empty Linux tar member: {name}")
            allowed = name in required or re.fullmatch(
                rf"{re.escape(root)}/share/icons/hicolor/[0-9]+x[0-9]+/apps/{re.escape(APP_ID)}\.png", name,
            )
            if not allowed:
                raise ValueError(f"unexpected Linux tar member: {name}")
            files.add(name)
            if name == executable:
                if not entry.mode & 0o111:
                    raise ValueError("Linux binary is not executable")
                with archive.extractfile(entry) as binary:
                    check_elf(binary.read(64))
        if not required <= files:
            raise ValueError(f"missing Linux tar members: {sorted(required - files)}")


def check_formats(tag: str, directory: Path) -> None:
    version = version_of(tag)
    for suffix in SUFFIXES:
        path = directory / f"Flowie-{version}-{suffix}"
        if suffix.endswith(".dmg"):
            with path.open("rb") as file:
                file.seek(-512, 2)
                if file.read(4) != b"koly":
                    raise ValueError(f"missing UDIF trailer: {path.name}")
        elif suffix.endswith(".exe"):
            with path.open("rb") as file:
                check_pe(file.read(65536))  # Inno's launcher itself may be 32-bit.
        elif suffix.endswith(".zip"):
            check_zip(path)
        elif suffix.endswith(".tar.gz"):
            check_tar(path, version)
        elif suffix.endswith(".AppImage"):
            with path.open("rb") as file:
                check_elf(file.read(64), appimage=True)


def render(tag: str, sums: dict[str, str], out: Path) -> None:
    version = version_of(tag)
    if set(sums) != set(filenames(tag)) or any(not re.fullmatch(r"[a-f0-9]{64}", s) for s in sums.values()):
        raise ValueError("missing or invalid verified checksums")
    release_url = f"https://github.com/{REPO}/releases/download/{tag}"
    name = lambda suffix: f"Flowie-{version}-{suffix}"
    url = lambda suffix: f"{release_url}/{name(suffix)}"
    digest = lambda suffix: sums[name(suffix)]

    def save(path: str, content: str) -> None:
        dest = out / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(content, encoding="utf-8")

    def cask(token: str) -> None:
        rc = token == "flowie@rc"
        other = "flowie" if rc else "flowie@rc"
        display = "Flowie RC" if rc else "Flowie"
        desc = ("Keyboard-first outliner, RC update channel" if rc
                else "Keyboard-first outliner with zoomable bullets, math and local storage")
        livecheck = (
            '    url "https://flowie.org/updates/rc.json"\n'
            '    regex(/^(\\d+\\.\\d+\\.\\d+(?:-rc\\.\\d+)?)$/i)\n'
            '    strategy :json do |json, regex|\n'
            '      json["version"]&.[](regex, 1)\n'
            '    end'
            if rc else '    url :url\n    strategy :github_latest'
        )
        save(f"homebrew/Casks/{token}.rb", f'''cask "{token}" do
  arch arm: "arm64", intel: "x64"

  version "{version}"
  sha256 arm:   "{digest("macos-arm64.dmg")}",
         intel: "{digest("macos-x64.dmg")}"

  url "https://github.com/{REPO}/releases/download/v#{{version}}/Flowie-#{{version}}-macos-#{{arch}}.dmg"
  name "{display}"
  desc "{desc}"
  homepage "https://flowie.org/"

  livecheck do
{livecheck}
  end

  conflicts_with cask: "{other}"
  depends_on macos: :ventura

  app "Flowie.app"

  zap trash: [
    "~/Library/Application Support/Flowie",
    "~/Library/Saved Application State/flowie.spokey.cn.savedState",
  ]

  caveats <<~EOS
    This is the open-source build: unsandboxed, with its outline in
    ~/Library/Application Support/Flowie. The Mac App Store version installs to the
    same /Applications/Flowie.app, as does {other}; keep only one.
    Use brew upgrade --cask {token} to update. Do not switch back from a
    newer RC until a newer Stable is released; keep your outline data.
  EOS
end
''')

    candidate = release_channel(tag) == "rc"
    if not candidate:
        cask("flowie")
    cask("flowie@rc")

    report = {"tag": tag, "channel": "rc" if candidate else "stable", "assets": sums,
              "winget": "not generated for RC" if candidate else "validation candidate",
              "scoop": "not generated for RC" if candidate else "staged; do not publish",
              "aur": "not generated for RC" if candidate else "staged; do not publish"}
    save("report.json", json.dumps(report, indent=2, sort_keys=True) + "\n")
    if candidate:
        return
    winget_dir = f"winget/manifests/f/Flowie/Flowie/{version}"
    manifest_version = "1.6.0"
    common = f'PackageIdentifier: Flowie.Flowie\nPackageVersion: "{version}"\n'
    base = f"{winget_dir}/Flowie.Flowie"
    save(f"{base}.yaml", common + f"""DefaultLocale: en-US
ManifestType: version
ManifestVersion: {manifest_version}
""")
    save(f"{base}.locale.en-US.yaml", common + f"""PackageLocale: en-US
Publisher: Flowie
PublisherUrl: https://flowie.org/
PublisherSupportUrl: https://github.com/{REPO}/issues
PackageName: Flowie
PackageUrl: https://flowie.org/
License: GPL-3.0-or-later
LicenseUrl: https://github.com/{REPO}/blob/{tag}/LICENSE
ShortDescription: Keyboard-first outliner with zoomable bullets, math and local storage
Moniker: flowie
ManifestType: defaultLocale
ManifestVersion: {manifest_version}
""")
    save(f"{base}.installer.yaml", common + f"""InstallerType: inno
Scope: user
UpgradeBehavior: install
InstallerSwitches:
  Silent: /VERYSILENT /SUPPRESSMSGBOXES /NORESTART
  SilentWithProgress: /SILENT /SUPPRESSMSGBOXES /NORESTART
  InstallLocation: /DIR="<INSTALLPATH>"
Installers:
- Architecture: x64
  InstallerUrl: {url("windows-x64-setup.exe")}
  InstallerSha256: {digest("windows-x64-setup.exe").upper()}
  ProductCode: "{PRODUCT_CODE}"
  AppsAndFeaturesEntries:
  - DisplayName: Flowie
    Publisher: Flowie
    DisplayVersion: "{version}"
    ProductCode: "{PRODUCT_CODE}"
ManifestType: installer
ManifestVersion: {manifest_version}
""")
    # Keep the package-manager marker in the versioned executable's directory so
    # both shims and direct launches use package-managed updates. Legacy binaries
    # ignore it; do not submit until a version supporting it ships and is smoke-tested.
    scoop = {
        "version": version, "description": "Keyboard-first outliner",
        "homepage": "https://flowie.org/", "license": "GPL-3.0-or-later",
        "architecture": {"64bit": {"url": url("windows-x64.zip"), "hash": digest("windows-x64.zip")}},
        "extract_dir": "Flowie", "bin": "Flowie.exe", "shortcuts": [["Flowie.exe", "Flowie"]],
        "post_install": "New-Item -Path (Join-Path $dir 'flowie.package-managed') -ItemType File -Force | Out-Null",
    }
    save("staged/scoop/flowie.json", json.dumps(scoop, indent=2) + "\n")
    save("staged/aur/PKGBUILD", f'''# STAGED ONLY: dependency audit and package-manager updater test required before AUR submission.
pkgname=flowie-bin
pkgver={version}
pkgrel=1
pkgdesc='Keyboard-first outliner'
arch=('x86_64')
url='https://flowie.org/'
license=('GPL-3.0-or-later')
depends=('glibc' 'gcc-libs' 'fontconfig' 'freetype2' 'wayland' 'libxkbcommon'
         'libxkbcommon-x11' 'libxcb' 'libx11' 'mesa' 'vulkan-icd-loader'
         'hicolor-icon-theme' 'shared-mime-info')
provides=('flowie')
conflicts=('flowie')
options=('!strip')
source=('{url("linux-x86_64.tar.gz")}')
sha256sums=('{digest("linux-x86_64.tar.gz")}')

package() {{
  cd "$srcdir/Flowie-$pkgver-linux-x86_64"
  install -Dm755 bin/flowie "$pkgdir/usr/bin/flowie"
  install -Dm644 /dev/null "$pkgdir/usr/bin/flowie.package-managed"
  install -d "$pkgdir/usr/share"
  cp -r share/. "$pkgdir/usr/share/"
}}
''')


def check_contract(root: Path) -> None:
    """Catch drift between release packaging and the distribution manifest contract."""
    checksum = (root / "xtask/src/checksum.rs").read_text(encoding="utf-8")
    match = re.search(r"const RELEASE_SUFFIXES:\s*&\[&str\]\s*=\s*&\[(.*?)\];", checksum, flags=re.DOTALL)
    if not match or set(re.findall(r'"([^"]+)"', match[1])) != set(SUFFIXES):
        raise ValueError("xtask release asset suffixes changed; update Distribution CI")
    installer = (root / "assets/windows/flowie.iss").read_text(encoding="utf-8-sig")
    for line in (
        "AppId={" + PRODUCT_CODE.removesuffix("_is1"),
        "AppPublisher=Flowie", "AppVersion={#AppVersion}",
        "PrivilegesRequired=lowest", "ArchitecturesAllowed=x64compatible",
    ):
        if line not in installer.splitlines():
            raise ValueError(f"Inno installer contract changed: {line}")
    desktop = (root / f"assets/linux/{APP_ID}.desktop").read_text(encoding="utf-8")
    for line in ("Exec=flowie %F", f"Icon={APP_ID}"):
        if line not in desktop.splitlines():
            raise ValueError(f"Linux desktop entry changed: {line}")


def verify_context(report_file: Path, version: str, channel: str, homebrew_casks: Path | None = None) -> None:
    """Check that the native job environment matches the verified candidate report."""
    tag = "v" + version
    version_of(tag)
    report = json.loads(report_file.read_text(encoding="utf-8"))
    if report.get("tag") != tag or report.get("channel") != channel or release_channel(tag) != channel:
        raise ValueError("native runner version/channel does not match verified release report")
    sums = report.get("assets", {})
    if set(sums) != set(filenames(tag)) or any(not re.fullmatch(r"[a-f0-9]{64}", s) for s in sums.values()):
        raise ValueError("native runner report does not describe the complete desktop release")
    if homebrew_casks is not None:
        # Homebrew 6 requires explicit trust before loading third-party Ruby.
        # Trust only the canonical casks generated from the verified report,
        # never arbitrary files in a downloaded manifest artifact.
        if not homebrew_casks.is_dir() or homebrew_casks.is_symlink():
            raise ValueError("unexpected Homebrew cask directory")
        with tempfile.TemporaryDirectory(prefix="flowie-dist-casks-") as work:
            render(tag, sums, Path(work))
            expected = {p.name: p for p in (Path(work) / "homebrew/Casks").iterdir()}
            actual = {p.name: p for p in homebrew_casks.iterdir()}
            if actual.keys() != expected.keys():
                raise ValueError("Homebrew cask set does not match verified release")
            for name, path in actual.items():
                if not path.is_file() or path.is_symlink() or path.read_bytes() != expected[name].read_bytes():
                    raise ValueError(f"Homebrew cask differs from verified release: {name}")


def verify_native_file(report_file: Path, asset: Path) -> None:
    report = json.loads(report_file.read_text(encoding="utf-8"))
    if asset.name not in filenames(report["tag"]) or not asset.is_file() or asset.is_symlink():
        raise ValueError("unexpected native test asset")
    if sha256(asset) != report["assets"].get(asset.name):
        raise ValueError("native test asset differs from the attested release")


def smoke(binary: Path) -> None:
    # Use the same non-GUI MCP entry point as xtask's smoke test. The isolated
    # temporary database ensures no test opens or changes a real outline.
    request = (
        '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}\n'
        '{"jsonrpc":"2.0","id":2,"method":"ping","params":{}}\n'
    )
    with tempfile.TemporaryDirectory(prefix="flowie-dist-smoke-") as work:
        result = subprocess.run(
            [str(binary.resolve()), "mcp"], input=request, text=True,
            encoding="utf-8", stdout=subprocess.PIPE, timeout=60, check=True,
            env={**os.environ, "FLOWIE_DB": str(Path(work) / "smoke.sqlite")},
        )
    replies = {reply["id"]: reply for line in result.stdout.splitlines() if line.strip()
               for reply in [json.loads(line)] if "id" in reply}
    init = replies.get(1, {}).get("result", {})
    if (init.get("protocolVersion") != "2025-11-25"
            or init.get("serverInfo", {}).get("name") != "flowie"
            or replies.get(2, {}).get("result") != {}):
        raise ValueError("MCP initialize/ping smoke test failed")
    print(f"Smoke test passed: {binary.name}")


def prepare_release(tag: str, downloads: Path, out: Path) -> None:
    if out.exists():
        raise ValueError("output directory already exists")
    sums = download_release(tag, downloads)
    check_formats(tag, downloads)
    render(tag, sums, out)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    contract = sub.add_parser("contract")
    contract.add_argument("--root", type=Path, default=Path("."))
    dry = sub.add_parser("release")
    dry.add_argument("--tag", required=True)
    dry.add_argument("--downloads", type=Path, required=True)
    dry.add_argument("--out", type=Path, required=True)
    context = sub.add_parser("context")
    context.add_argument("report", type=Path)
    context.add_argument("--version", required=True)
    context.add_argument("--channel", required=True)
    context.add_argument("--homebrew-casks", type=Path)
    native = sub.add_parser("verify-file")
    native.add_argument("report", type=Path)
    native.add_argument("asset", type=Path)
    smoke_parser = sub.add_parser("smoke")
    smoke_parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "contract":
            check_contract(args.root)
        elif args.command == "release":
            prepare_release(args.tag, args.downloads, args.out)
        elif args.command == "context":
            verify_context(args.report, args.version, args.channel, args.homebrew_casks)
        elif args.command == "verify-file":
            verify_native_file(args.report, args.asset)
        else:
            smoke(args.binary)
    except (ValueError, OSError, KeyError, tarfile.TarError, zipfile.BadZipFile, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"distribution validation failed: {exc}\n")


if __name__ == "__main__":
    main()
