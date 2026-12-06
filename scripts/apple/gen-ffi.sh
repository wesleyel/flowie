#!/bin/sh
# Generate UniFFI Swift bindings for flowie-ffi into <out-dir>, and with --install-kit
# copy the Swift sources, headers, and combined module map into apple/FlowieKit.
set -eu
cd "$(dirname "$0")/../.."
lib=$1
out=$2
install_kit=${3:-}

rm -rf "$out" && mkdir -p "$out"
cargo run -q -p flowie-ffi --features bindgen --bin uniffi-bindgen --locked -- \
    generate --library "$lib" --language swift --out-dir "$out"

if [ "$install_kit" = "--install-kit" ]; then
    pkg=apple/FlowieKit
    mkdir -p "$pkg/Sources/FlowieFFI" "$pkg/Sources/flowie_ffiFFI/include"
    # UniFFI writes one binding per crate with exported types: the facade's (flowie-doc) and
    # flowie-ffi's. Both go into FlowieFFI, their C modules into one module map.
    cp "$out/flowie_doc.swift" "$out/flowie_ffi.swift" "$pkg/Sources/FlowieFFI/"
    cp "$out/flowie_docFFI.h" "$out/flowie_ffiFFI.h" "$pkg/Sources/flowie_ffiFFI/include/"
    for module in flowie_docFFI flowie_ffiFFI; do
        cat "$out/$module.modulemap"
        echo
    done >"$pkg/Sources/flowie_ffiFFI/include/module.modulemap"
fi
