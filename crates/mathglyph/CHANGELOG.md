# Changelog

All notable changes to `mathglyph` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- Render invalid multi-line LaTeX formulas line-by-line in `MathElement` instead of passing embedded newlines to GPUI's `shape_line`.

## [0.1.0] - 2026-12-07

### Added

- Headless KaTeX-compatible math layout built on RaTeX (`layout`, `MathLayout`, re-exported `Color`, `DisplayItem`, `PathCommand`) with bounded global caching and `wasm32-unknown-unknown` / FFI compatibility.
- Embedded KaTeX TrueType font table (`FONT_FILES`, `font_bytes`), `'m'`-glyph face detection (`katex_has_m_glyph`), and cached `ttf-parser` vector glyph outline extraction (`katex_glyph_outline`).
- Optional `gpui` feature (`gpui-pre = "0.3.14"`) providing `load_fonts`, `paint`, and the `MathElement` / `math` element with automatic vector-outline fallback for `'m'`-less KaTeX math fonts (`KaTeX_AMS`, `KaTeX_Size1`–`KaTeX_Size4`).
- Interactive GPUI example (`examples/math_demo.rs`).
