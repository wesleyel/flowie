# Changelog

All notable changes to `midrank` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-07

### Added

- Base-62 ASCII byte-order fractional indexing (`0-9A-Za-z`) compatible with Rust `str::cmp`, `[u8]::cmp`, and SQLite `BINARY` collation.
- Signed variable-length integer prefix (`a..z` / `Z..A`) with `SMALLEST_INTEGER` lower-bound guard for logarithmic key growth on appends and prepends.
- 4-digit non-zero-terminated random jitter suffix (`between`) to prevent key collisions across concurrent offline / CRDT insertions.
- Deterministic `between_with(a, b, entropy)` helper for reproducible tests, simulations, and caller-managed entropy sources.
- `n_between(a, b, n)` bulk generator using integer stepping at list ends and recursive bisection between bounds.
- `is_valid(key)` key format validator.
- Out-of-the-box `wasm32-unknown-unknown` target support.
