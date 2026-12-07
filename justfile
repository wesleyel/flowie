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
    RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --locked

test:
    RUSTFLAGS="-D warnings" cargo test --workspace --locked

check-formats:
    bash scripts/ci/check-formats.sh

check-notes:
    bash scripts/release/release-notes.sh --check

check-gpui:
    bash scripts/ci/check-gpui-patches.sh --check

check-crates *args:
    bash scripts/ci/check-crates.sh {{args}}

check-wasm:
    cargo check --locked -p flowie-core -p flowie-sync -p midrank -p mathglyph -p scrollmap -p treeloom --no-default-features --target wasm32-unknown-unknown
    sh scripts/ci/wasm-check.sh

check-apple:
    sh scripts/apple/package-check.sh

build-web:
    sh scripts/release/build-web.sh

# Run the flowie-core large-outline benchmark (fetches moby_dick.opml if missing).
bench-core *args:
    python3 scripts/bench/fetch.py moby-dick
    cargo bench -p flowie-core --bench large_outline {{ if args == "" { "" } else { "-- " + args } }}

# Run the flowie-app synthetic super-outline benchmark.
bench-app *args:
    cargo bench -p flowie-app --bench super_outline {{ if args == "" { "" } else { "-- " + args } }}

# Run repeated hyperfine Wikipedia benchmarks (fetches public corpora for default paths).
bench-wiki zh='target/bench-data/public-wiki/wiki-zh.md' en='target/bench-data/public-wiki/wiki-en.md' *args:
    @if [ "{{zh}}" = "target/bench-data/public-wiki/wiki-zh.md" ] && [ "{{en}}" = "target/bench-data/public-wiki/wiki-en.md" ]; then python3 scripts/bench/fetch.py wikipedia; fi
    python3 scripts/bench/wikipedia.py "{{zh}}" "{{en}}" {{args}}

screenshots-mac *args:
    python3 scripts/screenshots/macos.py {{args}}

screenshots-mac-frame:
    python3 scripts/screenshots/macos_frame.py

screenshots-ios *args:
    python3 scripts/screenshots/ios.py {{args}}

# Record the 1+6 showcase GIFs and MP4s (e.g. `just demo-gif --only hero --no-build`).
demo-gif *args:
    python3 scripts/screenshots/demo_gif.py {{args}}

setup-wiki:
    sh scripts/setup-wiki.sh
