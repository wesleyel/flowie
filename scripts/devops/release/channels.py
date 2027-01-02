"""Classify *published desktop* releases, never by GitHub's creation date.

Stable follows X.Y.Z; RC follows the highest X.Y.Z or X.Y.Z-rc.N.
The RC format is intentionally unchanged for existing clients and migrations.
"""
import argparse
import json
import re
import sys

_NUMBER = r"(?:0|[1-9][0-9]*)"
_TAG = re.compile(rf"v({_NUMBER})\.({_NUMBER})\.({_NUMBER})(?:-rc\.({_NUMBER}))?")


def release_key(tag):
    match = _TAG.fullmatch(tag)
    if not match:
        raise ValueError(f"not a Flowie desktop release tag: {tag!r}")
    major, minor, patch, rc = match.groups()
    # Stable > all RCs of the same core; RC numbers compare numerically.
    return int(major), int(minor), int(patch), rc is None, int(rc or 0)


def channel(tag):
    return "stable" if release_key(tag)[3] else "rc"


def newest_tag(releases, lane, including=None):
    tags = []
    # gh api --paginate --slurp yields a list of pages.
    for page in releases:
        for release in page:
            tag = release.get("tag_name", "")
            if release.get("draft") is not False:
                continue
            try:
                kind = channel(tag)
            except ValueError:
                continue
            # Refuse contradictory metadata rather than expose a preview as stable.
            if release.get("prerelease") is not (kind == "rc"):
                continue
            if lane == "stable" and kind != "stable":
                continue
            tags.append(tag)
    if including is not None:
        if channel(including) == "stable" or lane == "rc":
            tags.append(including)
    return max(tags, key=release_key, default="")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    classify = sub.add_parser("classify")
    classify.add_argument("tag")
    latest = sub.add_parser("latest")
    latest.add_argument("lane", choices=["stable", "rc"])
    latest.add_argument("--including", help="also consider the tag currently being published")
    args = parser.parse_args()
    if args.command == "classify":
        print(channel(args.tag))
    else:
        print(newest_tag(json.load(sys.stdin), args.lane, args.including))


if __name__ == "__main__":
    main()
