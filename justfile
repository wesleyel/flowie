# Task runner entrypoints for local development, checks, and benchmarks.

default:
    @just --list

# Run the desktop app in dev mode.
run:
    cargo run -p flowie-app

# Check formatting, clippy, SQLite formats, and bilingual release notes.
check: fmt clippy check-formats check-notes

fmt:
    cargo fmt --all -- --check

clippy:
    cargo clippy --workspace --all-targets --locked -- -D warnings

test:
    cargo test -p flowie-app --lib --locked
    cargo test -p flowie-app --tests --locked
    cargo test -p flowie-editor -p flowie-ui -p xtask --locked

check-formats:
    cargo run -p xtask --locked --quiet -- check-formats

check-notes:
    cargo run -p xtask --locked --quiet -- check-notes --check

check-gpui:
    bash scripts/ci/check-gpui-patches.sh --check

check-crates *args:
    cargo run -p xtask --locked --quiet -- crate check {{args}}

check-wasm:
    cargo check --locked -p flowie-core -p flowie-sync -p midrank -p mathglyph -p outlinemd -p scrollmap -p treeloom --no-default-features --target wasm32-unknown-unknown
    cargo run -p xtask --locked --quiet -- web check

check-apple:
    sh scripts/apple/package-check.sh

build-web:
    cargo run -p xtask --locked --quiet -- web build

# Run the flowie-core large-outline benchmark (fetches moby_dick.opml if missing).
bench-core *args:
    python3 scripts/bench/fetch.py moby-dick
    cargo bench -p flowie-core --bench large_outline {{ if args == "" { "" } else { "-- " + args } }}

# Run the flowie-app synthetic super-outline benchmark.
bench-app *args:
    cargo bench -p flowie-app --bench super_outline {{ if args == "" { "" } else { "-- " + args } }}

# Run the flowie-doc sync benchmark (two outlines syncing through an in-memory server).
bench-sync *args:
    cargo bench -p flowie-doc --bench sync_outline {{ if args == "" { "" } else { "-- " + args } }}

# Run repeated hyperfine Wikipedia benchmarks (fetches public corpora for default paths).
bench-wiki zh='target/bench-data/public-wiki/wiki-zh.md' en='target/bench-data/public-wiki/wiki-en.md' *args:
    @if [ "{{zh}}" = "target/bench-data/public-wiki/wiki-zh.md" ] && [ "{{en}}" = "target/bench-data/public-wiki/wiki-en.md" ]; then python3 scripts/bench/fetch.py wikipedia; fi
    python3 scripts/bench/wikipedia.py "{{zh}}" "{{en}}" {{args}}

# Run the full release benchmark suite and record a versioned snapshot in docs/dev/benchmarks.json.
# Arguments pass through quoted, so `--summary-en "…"` may hold spaces.
[positional-arguments]
bench-record version='' *args:
    v="$1"; shift; python3 scripts/bench/record.py ${v:+--version "$v"} "$@"

setup-wiki:
    sh scripts/setup-wiki.sh
