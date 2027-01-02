"""Validate nightly staging artifacts. This script never publishes or assigns download URLs."""
import argparse
import datetime as dt
import hashlib
import json
from pathlib import Path
import re

from channels import channel

_NUM = r"(?:0|[1-9][0-9]*)"
_NIGHTLY = re.compile(rf"({_NUM}\.{_NUM}\.{_NUM})-nightly\.(\d{{8}})\.([1-9][0-9]*)\.([1-9][0-9]*)")
_ASSETS = {
    "macos_arm64": "macos-arm64.dmg",
    "macos_x64": "macos-x64.dmg",
    "windows_x64": "windows-x64.zip",
    "windows_x64_setup": "windows-x64-setup.exe",
    "linux_appimage": "linux-x86_64.AppImage",
    "linux_tar_gz": "linux-x86_64.tar.gz",
}


def parse_nightly(version):
    match = _NIGHTLY.fullmatch(version)
    if not match:
        raise ValueError(f"invalid Nightly version {version!r}")
    core, date, run, attempt = match.groups()
    date = dt.datetime.strptime(date, "%Y%m%d").date()
    return core, date, int(run), int(attempt)


def version_for(core, run, attempt, date=None):
    if channel("v" + core) != "stable":
        raise ValueError("Nightly marketing version must be a plain workspace version")
    date = date or dt.datetime.now(dt.timezone.utc).date()
    version = f"{core}-nightly.{date:%Y%m%d}.{run}.{attempt}"
    parse_nightly(version)
    return version


def staged_manifest(version, commit, dist):
    _, date, run, attempt = parse_nightly(version)
    if not re.fullmatch(r"[a-fA-F0-9]{40}", commit):
        raise ValueError("expected full git SHA")
    dist = Path(dist)
    assets = {}
    lines = []
    for key, suffix in _ASSETS.items():
        name = f"Flowie-{version}-{suffix}"
        path = dist / name
        if not path.is_file() or path.stat().st_size <= 0:
            raise ValueError(f"missing or empty Nightly asset {name}")
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        assets[key] = {"name": name, "size": path.stat().st_size, "sha256": digest}
        lines.append(f"{digest}  {name}")
    result = {
        "channel": "nightly",
        "published": False,
        "prerelease": True,
        "source": "main",
        "version": version,
        "date": date.isoformat(),
        "commit": commit.lower(),
        "run_number": run,
        "run_attempt": attempt,
        "assets": assets,
    }
    # Only a separately authorized signed publication step can create public URLs.
    (dist / "SHA256SUMS.txt").write_text("\n".join(lines) + "\n")
    (dist / "nightly-staging.json").write_text(json.dumps(result, indent=2) + "\n")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)
    version = sub.add_parser("version")
    version.add_argument("core")
    version.add_argument("run")
    version.add_argument("attempt")
    manifest = sub.add_parser("manifest")
    manifest.add_argument("version")
    manifest.add_argument("commit")
    manifest.add_argument("dist", type=Path)
    args = parser.parse_args()
    if args.cmd == "version":
        print(version_for(args.core, args.run, args.attempt))
    else:
        staged_manifest(args.version, args.commit, args.dist)


if __name__ == "__main__":
    main()
