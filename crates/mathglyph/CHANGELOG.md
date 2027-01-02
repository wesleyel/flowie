# Changelog

All notable changes to `mathglyph` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Shared paint-only `rule_raster_span` helper for native, web, and FFI renderers.
- Fault-tolerant live-editing layout (`layout_tolerant`, `TolerantLayout`, `ToleranceStatus`, `RecoveryCode`, `RepairDiagnostic`) built on RaTeX's single-pass `throwOnError: false` parser mode (`ratex_parser::parse_tolerant`): broken fragments become colored literal nodes with byte-spanned diagnostics (preserving each parser `ParseError` `message` alongside `code` and `span`) while the rest of the formula keeps its normal typesetting, plus an isolated ring cache for transient typing prefixes.
- Public-corpus regression suite (`tests/tolerant_corpus.rs`, KaTeX and RaTeX test formulas): exact parity with strict layout on valid formulas, recovery of invalid ones, every typing prefix, mid-formula mutations and multi-threaded cache isolation.

### Changed

- Depend on the `wesleyel/RaTeX` fork (`feat/throw-on-error`) until `throwOnError: false` lands upstream; `ratex-lexer` is no longer a direct dependency.
- Replace full-wipe primary layout and glyph-outline caches with two-generation (`TwoGenCache`) rotation so capacity turnover never triggers an eviction cliff across active formulas.

### Fixed

- Pixel-align semantic horizontal math rules at or below one device pixel without changing layout or thicker rules.
- Resolved glyphs are no longer shared between GPUI apps in one process: a second app could paint a glyph from the wrong font, or panic on Linux.
- Mark the embedded Italic and Bold KaTeX faces as italic/bold when `load_fonts` registers them (the upstream files flag every face as Regular), so text systems that match faces by style flags (cosmic-text, as on the web and Linux) no longer draw upright `KaTeX_Main` glyphs from the Italic face.
- Skip control characters when resolving glyphs instead of handing them to GPUI's text shaper, which asserts on newlines.
- Render invalid multi-line LaTeX formulas line-by-line in `MathElement` instead of passing embedded newlines to GPUI's `shape_line`.

## [0.1.0] - 2026-12-07

### Added

- Headless KaTeX-compatible math layout built on RaTeX (`layout`, `MathLayout`, re-exported `Color`, `DisplayItem`, `PathCommand`) with bounded global caching and `wasm32-unknown-unknown` / FFI compatibility.
- Embedded KaTeX TrueType font table (`FONT_FILES`, `font_bytes`), `'m'`-glyph face detection (`katex_has_m_glyph`), and cached `ttf-parser` vector glyph outline extraction (`katex_glyph_outline`).
- Optional `gpui` feature (`gpui-pre = "0.3.14"`) providing `load_fonts`, `paint`, and the `MathElement` / `math` element with automatic vector-outline fallback for `'m'`-less KaTeX math fonts (`KaTeX_AMS`, `KaTeX_Size1`–`KaTeX_Size4`).
- Interactive GPUI example (`examples/math_demo.rs`).
