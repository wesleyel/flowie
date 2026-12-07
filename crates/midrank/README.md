# midrank

Concurrent-safe Base-62 fractional indexing keys with native ASCII byte-order sorting.

`midrank` generates compact string keys for user-ordered lists, outliners, and CRDT / local-first databases so a new item can always be inserted between any two neighbours in `O(1)` without renumbering or rewriting existing keys.

> **Note:** Extracted from [Flowie](https://github.com/wesleyel/flowie).

## Features

- **Native byte-order sorting** — keys use the ASCII-ordered Base-62 alphabet (`0-9A-Za-z`), so Rust `str::cmp`, `[u8]::cmp`, UTF-8 lexicographic order, B-tree indexes, and SQLite's default `BINARY` collation (`ORDER BY rank`) all produce the exact same order without custom comparators.
- **Logarithmic growth on appends & prepends** — a signed variable-length integer prefix (`a..z` for non-negative lengths `2..27`, `Z..A` for negative lengths `2..27`) steps cleanly at both ends of a list (`<= 8` bytes even after 10,000 consecutive appends).
- **Concurrent / offline collision avoidance** — every generated key appends a 4-digit random jitter suffix (`62^3 × 61 ≈ 14.5M` combinations per insertion slot), preventing sibling rank collisions when offline devices or CRDT peers concurrently insert at the same position.
- **Deterministic & bulk helpers** — `between_with` accepts caller-supplied entropy for reproducible tests and simulations, and `n_between` produces short, balanced runs for pastes and imports.
- **`wasm32` support** — compiles out of the box for `wasm32-unknown-unknown` as well as native targets.

## Why Base-62 + signed integer prefix + 4-digit jitter?

1. **SQLite `BINARY` and `str::cmp` equivalence**: Standard Base-64 alphabets (`A-Za-z0-9+/`) do not follow ASCII code-point order, breaking plain `ORDER BY rank` queries and standard string comparisons. Base-62 in `0-9` (`0x30..0x39`), `A-Z` (`0x41..0x5A`), `a-z` (`0x61..0x7A`) order is strictly monotonic in raw ASCII bytes.
2. **Unbounded two-sided lists without long keys**: Pure midpoint bisection grows linearly (`1` digit per insert) when users repeatedly append or prepend. Encoding a variable-width signed integer prefix (`… < Yzz < Z0 < … < Zz < a0 < a1 < … < az < b00 < …`, reserving `A` followed by 26 `0`s so space always exists before any valid key) keeps sequential insertions compact while still falling back to base-62 fractional midpoints between adjacent integers.
3. **CRDT & local-first concurrency**: Deterministic fractional indexing (`between("a0", "a1") -> "a0V"`) guarantees a collision whenever two offline replicas insert between the same two siblings. `midrank` first computes a deterministic base key guaranteed *never* to be a prefix of the upper bound `b`, then appends 4 base-62 digits of random jitter (with a non-zero final digit to preserve the fractional no-trailing-zero invariant). Both keys stay strictly within `(a, b)` while colliding with probability `< 7 × 10^-8` per concurrent pair (any residual tie can be broken by item ID).

## Usage

Add `midrank` to `Cargo.toml`:

```toml
[dependencies]
midrank = "0.1"
```

Generate and validate rank keys:

```rust
// Insert into an empty list, then append, prepend, and bisect:
let first = midrank::between(None, None);
let last = midrank::between(Some(&first), None);
let head = midrank::between(None, Some(&first));
let mid = midrank::between(Some(&first), Some(&last));

assert!(midrank::is_valid(&mid));
assert!(head < first && first < mid && mid < last);

// Bulk-generate short, evenly balanced keys for pastes or imports:
let pasted = midrank::n_between(Some(&first), Some(&mid), 50);
assert_eq!(pasted.len(), 50);
assert!(first < pasted[0] && pasted[49] < mid);

// Deterministic generation with explicit entropy (tests, simulations, custom RNGs):
let r1 = midrank::between_with(Some("a0"), Some("a1"), 1);
let r2 = midrank::between_with(Some("a0"), Some("a1"), 2);
assert_ne!(r1, r2);
assert!("a0" < r1.as_str() && r1.as_str() < "a1");
assert!("a0" < r2.as_str() && r2.as_str() < "a1");
```

## `wasm32` Support

`midrank` builds directly on `wasm32-unknown-unknown` (`uuid` automatically enables its `js` entropy backend on `target_arch = "wasm32"` + `target_os = "unknown"`):

```bash
cargo check -p midrank --target wasm32-unknown-unknown
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.
