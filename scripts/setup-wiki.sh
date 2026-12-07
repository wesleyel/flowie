#!/bin/sh
# Bootstrap the local todo wiki (`wiki/`) and the `to` CLI on a fresh clone.
# Safe to run repeatedly (idempotent): clones $FLOWIE_WIKI_URL (or derives `<origin>.wiki.git`
# from `git remote get-url origin`), updates git excludes, and installs `to` from $FLOWIE_TO_GIT_URL
# when missing.
set -eu

cd "$(dirname "$0")/.."

if [ -f .env ]; then
    set -a
    # shellcheck disable=SC1091
    . ./.env
    set +a
fi

if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    echo "error: must be run inside the flowie git repository" >&2
    exit 1
fi

ensure_exclude_line() {
    file=$1
    line=$2
    mkdir -p "$(dirname "$file")"
    [ -f "$file" ] || : > "$file"
    if ! grep -Fxq -- "$line" "$file"; then
        if [ -s "$file" ] && [ "$(tail -c 1 "$file" | wc -l)" -eq 0 ]; then
            printf '\n' >> "$file"
        fi
        printf '%s\n' "$line" >> "$file"
    fi
}

wiki_url() {
    if [ -n "${FLOWIE_WIKI_URL:-}" ]; then
        printf '%s\n' "$FLOWIE_WIKI_URL"
        return
    fi
    origin_url=$(git remote get-url origin 2>/dev/null || true)
    if [ -z "$origin_url" ]; then
        echo "error: FLOWIE_WIKI_URL is not set and git remote 'origin' is missing" >&2
        exit 1
    fi
    base=${origin_url%.git}
    base=${base%/}
    printf '%s.wiki.git\n' "$base"
}

if [ ! -e wiki/.git ]; then
    if [ -d wiki ] && [ -n "$(ls -A wiki)" ]; then
        echo "error: wiki/ exists and is not empty, without wiki/.git" >&2
        exit 1
    fi
    url=$(wiki_url)
    echo "Cloning $url into wiki/..."
    git clone "$url" wiki
fi

main_exclude=$(git rev-parse --git-path info/exclude)
ensure_exclude_line "$main_exclude" "/wiki/"

wiki_exclude=$(git -C wiki rev-parse --git-path info/exclude)
case "$wiki_exclude" in
    /*) ;;
    *) wiki_exclude="wiki/$wiki_exclude" ;;
esac
ensure_exclude_line "$wiki_exclude" "/_private/"

if ! command -v to >/dev/null 2>&1 || ! to ls --json >/dev/null 2>&1; then
    if [ -z "${FLOWIE_TO_GIT_URL:-}" ]; then
        echo "error: 'to' CLI is missing or outdated; set FLOWIE_TO_GIT_URL to install it automatically" >&2
        exit 1
    fi
    if ! command -v cargo >/dev/null 2>&1; then
        echo "error: 'to' is missing or outdated and 'cargo' is not on PATH" >&2
        exit 1
    fi
    echo "Installing to from $FLOWIE_TO_GIT_URL..."
    if command -v to >/dev/null 2>&1; then
        cargo install --force --git "$FLOWIE_TO_GIT_URL"
    else
        cargo install --git "$FLOWIE_TO_GIT_URL"
    fi
fi

if command -v to >/dev/null 2>&1 && to ls --json >/dev/null 2>&1; then
    echo "Wiki setup ready (wiki/, todo.txt, and to CLI)."
else
    echo "error: wiki/ is ready, but 'to ls --json' failed; check todo.txt and Cargo's bin PATH" >&2
    exit 1
fi
