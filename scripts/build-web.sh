#!/bin/sh
# Build the browser version: web/pkg (flowie-wasm compiled to wasm, with its JS glue and
# types), then web/dist (the page, its worker and the wasm, type-checked against those types
# and bundled by Vite, with a service worker listing the built files).
# Serve it with: flowie-server serve --web web/dist
# Needs the wasm32-unknown-unknown target and rustup's llvm-tools (see scripts/wasm-check.sh).
set -eu
cd "$(dirname "$0")/.."
version=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock)
tools="$PWD/target/wasm-tools/$version"
if [ ! -x "$tools/bin/wasm-bindgen" ]; then
    cargo install wasm-bindgen-cli --version "$version" --locked --root "$tools"
fi
host=$(rustc -vV | sed -n 's/^host: //p')
AR_wasm32_unknown_unknown="$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-ar" \
    cargo build -p flowie-wasm --target wasm32-unknown-unknown --release --locked
"$tools/bin/wasm-bindgen" --target web --out-dir web/pkg target/wasm32-unknown-unknown/release/flowie_wasm.wasm
# Settings → About → Open-Source Notices: the Rust crates' licenses (cargo-about, when it is
# installed), then the npm packages' (web/scripts/notices.mjs). Kept out of git.
mkdir -p web/public
rm -f web/public/notices.txt
if command -v cargo-about >/dev/null 2>&1; then
    cargo about generate -c appstore/macos/about.toml -m crates/flowie-wasm/Cargo.toml \
        appstore/macos/about.hbs -o web/public/notices.txt 2>/dev/null || rm -f web/public/notices.txt
fi
(cd web && npm ci --no-audit --no-fund && node scripts/notices.mjs public/notices.txt && npm run check && npm run build)
echo "built web/pkg and web/dist"
