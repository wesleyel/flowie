#!/usr/bin/env bash
# Diff each patched GPUI crate in third_party/ against its pristine crates.io source.
#
# Usage:
#   bash scripts/devops/ci/check-gpui-patches.sh           # print a diff summary per crate
#   bash scripts/devops/ci/check-gpui-patches.sh --check   # also fail if the changed files differ from
#                                                # the "Changed files" list in FLOWIE-PATCH.md
#
# The upstream version is the `version` in the crate's own Cargo.toml (the patch is a copy of
# that release). The pristine source comes from $CARGO_HOME/registry/src/*/<name>-<version>,
# fetched with `cargo fetch` first if it is missing. Run it when bumping gpui, to see what a
# new upstream release changes under the patches.
set -euo pipefail
cd "$(dirname "$0")/../../.."

check=0
case "${1:-}" in
    "") ;;
    --check) check=1 ;;
    *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

crates=(gpui_platform_macos)
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
if ! command -v cargo >/dev/null; then
    echo "cargo not found" >&2
    exit 1
fi

# Files that cargo adds when packaging, or that are Flowie's own.
excludes=(--exclude=FLOWIE-PATCH.md --exclude=target --exclude=Cargo.toml.orig
    --exclude=.cargo_vcs_info.json --exclude=.cargo-ok --exclude=Cargo.lock --exclude=.DS_Store)

find_pristine() { # name version
    local d
    for d in "$cargo_home"/registry/src/*/"$1-$2"; do
        [ -d "$d" ] && { echo "$d"; return 0; }
    done
    return 1
}

status=0
for name in "${crates[@]}"; do
    dir="third_party/$name"
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$dir/Cargo.toml" | head -1)
    [ -n "$version" ] || { echo "$name: no version in $dir/Cargo.toml" >&2; exit 1; }

    if ! pristine=$(find_pristine "$name" "$version"); then
        echo "$name $version not in $cargo_home/registry/src, downloading it..." >&2
        tmp=$(mktemp -d)
        printf '[package]\nname = "fetch"\nversion = "0.0.0"\nedition = "2021"\n[lib]\npath = "lib.rs"\n[dependencies]\n%s = "=%s"\n' \
            "$name" "$version" >"$tmp/Cargo.toml"
        : >"$tmp/lib.rs"
        (cd "$tmp" && cargo fetch -q) || { echo "cannot fetch $name $version" >&2; rm -rf "$tmp"; exit 1; }
        rm -rf "$tmp"
        pristine=$(find_pristine "$name" "$version") || { echo "$name $version still missing" >&2; exit 1; }
    fi

    echo "== $name $version"
    echo "   pristine: $pristine"
    # `diff -rq` lines: "Files A and B differ" / "Only in DIR: FILE".
    changed=$({ diff -rq "${excludes[@]}" "$pristine" "$dir" || true; } | while IFS= read -r line; do
        # Balance each pattern inside $(...) for the macOS system Bash (3.2).
        case "$line" in
            ("Files "*" differ") line=${line#Files "$pristine"/}; echo "${line%% and *}" ;;
            ("Only in $pristine"*) line=${line#Only in "$pristine"}; line=${line#/}; line=${line/: //}; echo "${line#/}" ;;
            ("Only in $dir"*) line=${line#Only in "$dir"}; line=${line#/}; line=${line/: //}; echo "${line#/}" ;;
            (*) echo "$line" ;;
        esac
    done | sort)
    if [ -z "$changed" ]; then
        echo "   no differences"
    else
        echo "   changed files:"
        sed 's/^/     /' <<<"$changed"
        { diff -ru "${excludes[@]}" "$pristine" "$dir" || true; } | diffstat 2>/dev/null | sed 's/^/   /' || true
    fi

    if [ "$check" = 1 ]; then
        # The list is the bullet lines under "## Changed files" in FLOWIE-PATCH.md: "- `path`".
        listed=$(awk '/^## Changed files/{f=1;next} /^## /{f=0} f' "$dir/FLOWIE-PATCH.md" |
            sed -n 's/^- `\([^`]*\)`.*/\1/p' | sort)
        if [ "$listed" != "$changed" ]; then
            echo "   FAIL: FLOWIE-PATCH.md 'Changed files' differs from the real diff:" >&2
            diff <(echo "$listed") <(echo "$changed") | sed 's/^/     /' >&2 || true
            status=1
        else
            echo "   ok: matches FLOWIE-PATCH.md"
        fi
    fi
done
exit $status
