#!/usr/bin/env python3
"""Testable orchestration helpers for the Docker Image workflow."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
from channels import channel, newest_tag, release_key  # noqa: E402

DIGEST = re.compile(r"sha256:[0-9a-f]{64}")
TAG = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}")


def output(name, value):
    if "\n" in value or "\r" in value:
        raise ValueError(f"multiline output is not allowed: {name}")
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
        stream.write(f"{name}={value}\n")


def image_name():
    return f'{os.environ["REGISTRY"]}/{os.environ["GITHUB_REPOSITORY"].lower()}-server'


def rust_version(path):
    with path.open("rb") as stream:
        version = tomllib.load(stream).get("toolchain", {}).get("channel")
    if not isinstance(version, str) or not version:
        raise ValueError(f"missing toolchain.channel in {path}")
    return version


def export_digest(directory, digest):
    if not DIGEST.fullmatch(digest):
        raise ValueError("missing or invalid Buildx digest")
    directory.mkdir(parents=True, exist_ok=True)
    (directory / digest.removeprefix("sha256:")).touch()


def gh_pages(endpoint):
    raw = subprocess.check_output(["gh", "api", "--paginate", "--slurp", endpoint])
    pages = json.loads(raw)
    if not isinstance(pages, list) or not all(isinstance(page, list) for page in pages):
        raise ValueError(f"invalid GitHub API response for {endpoint}")
    return pages


def highest_stable(ref, releases, refs):
    if channel(ref) != "stable":
        return False
    # The desktop release can still be building when Docker finishes.
    latest = newest_tag(releases, "stable", including=ref)
    for page in refs:
        for item in page:
            raw = item.get("ref", "")
            if not raw.startswith("refs/tags/"):
                continue
            tag = raw.removeprefix("refs/tags/")
            try:
                if channel(tag) == "stable" and release_key(tag) > release_key(latest):
                    latest = tag
            except ValueError:
                continue
    return latest == ref


def check_latest():
    ref = os.environ["GITHUB_REF_NAME"]
    if channel(ref) != "stable":
        output("is_latest", "false")
        return
    repo = os.environ["GITHUB_REPOSITORY"]
    latest = highest_stable(
        ref, gh_pages(f"repos/{repo}/releases"),
        gh_pages(f"repos/{repo}/git/matching-refs/tags/v"),
    )
    output("is_latest", str(latest).lower())


def publish_manifest(directory, image, metadata_tags, expected=2):
    tags = [tag for tag in metadata_tags.splitlines() if tag]
    if not tags or any(
        not tag.startswith(f"{image}:") or not TAG.fullmatch(tag.removeprefix(f"{image}:"))
        for tag in tags
    ):
        raise ValueError("missing or invalid Docker metadata tags")
    files = sorted(directory.iterdir())
    if len(files) != expected or any(
        not file.is_file() or file.is_symlink() or not DIGEST.fullmatch("sha256:" + file.name)
        for file in files
    ):
        raise ValueError(f"expected exactly {expected} valid platform digest files")
    sources = [f"{image}@sha256:{file.name}" for file in files]
    tag_args = [arg for tag in tags for arg in ("-t", tag)]
    subprocess.run(["docker", "buildx", "imagetools", "create", *tag_args, *sources], check=True)
    # Preserve the exact byte hash of the pushed manifest, not a hash of parsed JSON.
    raw = subprocess.check_output(["docker", "buildx", "imagetools", "inspect", tags[0], "--raw"])
    if not raw:
        raise ValueError("Buildx returned an empty manifest")
    return "sha256:" + hashlib.sha256(raw).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("image")
    toolchain = sub.add_parser("toolchain")
    toolchain.add_argument("--file", type=Path, default=Path("rust-toolchain.toml"))
    digest = sub.add_parser("export-digest")
    digest.add_argument("directory", type=Path)
    sub.add_parser("latest")
    manifest = sub.add_parser("publish-manifest")
    manifest.add_argument("directory", type=Path)
    args = parser.parse_args()
    if args.command == "image":
        output("image", image_name())
    elif args.command == "toolchain":
        output("rust_version", rust_version(args.file))
    elif args.command == "export-digest":
        export_digest(args.directory, os.environ["BUILD_DIGEST"])
    elif args.command == "latest":
        check_latest()
    else:
        output("digest", publish_manifest(args.directory, os.environ["IMAGE"], os.environ["METADATA_TAGS"]))


if __name__ == "__main__":
    main()
