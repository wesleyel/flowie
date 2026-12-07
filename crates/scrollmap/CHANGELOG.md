# Changelog

All notable changes to `scrollmap` will be documented in this file.

## [Unreleased]

## [0.1.0] - 2026-12-07

### Added
- Zero-dependency `f64` `Fenwick` prefix-sum tree with $O(\log n)$ point updates and pixel-offset lookup (`find`).
- `HeightMap` and `ScrollTarget` with drag-freeze anti-jitter buffering (`freeze`), sub-half-pixel drift suppression, and range `splice` preserving pending measurements.
- Word- and CJK-aware `wrap_lines` helper for row-height prediction.
- Framework-agnostic `ScrollModel` trait with optional `(scroll_epoch, reset_epoch)` activity tracking.
- Optional `gpui` feature (`scrollmap::gpui`) providing macOS-style overlay `scrollbar`, `ScrollArea`, `ScrollbarStyle`, `Source`, and `ListState` ↔ `HeightMap` helpers (`list_scroll_px`, `list_max_scroll`, `scroll_list_to`, `scroll_list_by`).
