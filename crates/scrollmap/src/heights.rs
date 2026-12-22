//! Pure row-height bookkeeping: Fenwick prefix sums, drag-freezable height maps, and word-wrap
//! line counting.

use std::collections::HashMap;
use std::ops::Range;

const CHUNK_TARGET: usize = 256;
const CHUNK_MAX: usize = 512;

/// Prefix sums over item heights with `O(log n)` point updates and pixel-offset lookup.
///
/// Stores heights in `f64` so documents with hundreds of thousands of rows retain sub-pixel
/// precision even millions of pixels down.
///
/// # Example
///
/// ```
/// use scrollmap::Fenwick;
///
/// let mut heights = Fenwick::new(vec![24.0, 48.0, 36.0]);
/// assert_eq!(heights.total(), 108.0);
/// assert_eq!(heights.prefix(2), 72.0);
/// assert_eq!(heights.find(30.0), (1, 6.0));
///
/// heights.set(1, 20.0);
/// assert_eq!(heights.total(), 80.0);
/// assert_eq!(heights.find(50.0), (2, 6.0));
/// ```
#[derive(Debug, Clone, Default)]
pub struct Fenwick {
    chunks: Vec<Vec<f64>>,
    chunk_starts: Vec<usize>,
    chunk_sums: Vec<f64>,
    block_tree: Vec<f64>,
    len: usize,
}

impl Fenwick {
    /// Build a Fenwick tree from initial item heights in $O(n)$ time.
    pub fn new(values: Vec<f64>) -> Fenwick {
        let mut tree = Fenwick::default();
        tree.reset_from_slice(&values);
        tree
    }

    fn reset_from_slice<T: Copy + Into<f64>>(&mut self, values: &[T]) {
        self.len = values.len();
        let count = self.len.div_ceil(CHUNK_TARGET);
        self.chunks.resize_with(count, Vec::new);
        self.chunk_starts.clear();
        self.chunk_sums.clear();
        if values.is_empty() {
            self.block_tree.clear();
            return;
        }
        self.chunk_starts.reserve(count + 1);
        self.chunk_sums.reserve(count);
        let mut start = 0usize;
        self.chunk_starts.push(0);
        for (chunk, slice) in self.chunks.iter_mut().zip(values.chunks(CHUNK_TARGET)) {
            chunk.clear();
            chunk.extend(slice.iter().copied().map(Into::<f64>::into));
            self.chunk_sums.push(chunk.iter().copied().sum());
            start += slice.len();
            self.chunk_starts.push(start);
        }
        self.rebuild_block_tree();
    }

    fn rebuild_block_tree(&mut self) {
        self.block_tree.clone_from(&self.chunk_sums);
        let tree = &mut self.block_tree;
        for i in 0..tree.len() {
            let j = i | (i + 1);
            if j < tree.len() {
                tree[j] += tree[i];
            }
        }
    }

    #[inline]
    fn ord_for(&self, i: usize) -> usize {
        self.chunk_starts.partition_point(|&s| s <= i) - 1
    }

    #[inline]
    fn block_prefix(&self, ord: usize) -> f64 {
        let mut sum = 0.;
        let mut j = ord.min(self.block_tree.len());
        while j > 0 {
            sum += self.block_tree[j - 1];
            j &= j - 1;
        }
        sum
    }

    #[inline]
    fn add_block_delta(&mut self, ord: usize, delta: f64) {
        let mut j = ord;
        while j < self.block_tree.len() {
            self.block_tree[j] += delta;
            j |= j + 1;
        }
    }

    /// Number of items in the tree.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` if there are no items.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Height of item `i`, or `0.0` if out of bounds.
    pub fn get(&self, i: usize) -> f64 {
        if i >= self.len {
            return 0.;
        }
        let ord = self.ord_for(i);
        self.chunks[ord][i - self.chunk_starts[ord]]
    }

    /// Update item `i` to `value` in $O(\log n)$ time. Out-of-bounds indices are ignored.
    pub fn set(&mut self, i: usize, value: f64) {
        if i >= self.len {
            return;
        }
        let ord = self.ord_for(i);
        let off = i - self.chunk_starts[ord];
        let old = self.chunks[ord][off];
        let delta = value - old;
        self.chunks[ord][off] = value;
        self.chunk_sums[ord] += delta;
        self.add_block_delta(ord, delta);
    }

    /// Sum of heights of items `0..i` (clamped to `self.len()`).
    pub fn prefix(&self, i: usize) -> f64 {
        let i = i.min(self.len);
        if i == 0 {
            return 0.;
        }
        if i == self.len {
            return self.block_prefix(self.block_tree.len());
        }
        let ord = self.ord_for(i);
        let off = i - self.chunk_starts[ord];
        let mut sum = self.block_prefix(ord);
        for &v in &self.chunks[ord][..off] {
            sum += v;
        }
        sum
    }

    /// Sum of all item heights.
    pub fn total(&self) -> f64 {
        self.block_prefix(self.block_tree.len())
    }

    /// Find the item containing pixel offset `y` and the remaining offset within that item.
    ///
    /// Negative offsets clamp to `(0, 0.0)`. Offsets at or past [`total`](Self::total) return
    /// `(len - 1, get(len - 1))`, or `(0, 0.0)` when empty.
    pub fn find(&self, y: f64) -> (usize, f64) {
        if self.len == 0 {
            return (0, 0.);
        }
        let mut rest = y.max(0.);
        let m = self.block_tree.len();
        let mut ord = 0usize;
        let mut step = m.next_power_of_two();
        while step > 0 {
            let next = ord + step;
            if next <= m && self.block_tree[next - 1] <= rest {
                ord = next;
                rest -= self.block_tree[next - 1];
            }
            step /= 2;
        }
        if ord >= m {
            return (self.len - 1, self.get(self.len - 1));
        }
        while ord < m {
            let base = self.chunk_starts[ord];
            for (off, &v) in self.chunks[ord].iter().enumerate() {
                if v <= rest {
                    rest -= v;
                } else {
                    return (base + off, rest);
                }
            }
            ord += 1;
        }
        (self.len - 1, self.get(self.len - 1))
    }

    pub(crate) fn splice(&mut self, range: Range<usize>, replacement: Vec<f64>) {
        assert!(range.start <= range.end && range.end <= self.len, "Fenwick::splice range out of bounds");
        if range.is_empty() && replacement.is_empty() {
            return;
        }
        if self.len == 0 || (range.start == 0 && range.end == self.len) {
            *self = Fenwick::new(replacement);
            return;
        }
        if range.len() == replacement.len() && range.len() <= CHUNK_TARGET {
            for (i, value) in range.zip(replacement) {
                self.set(i, value);
            }
            return;
        }
        let (ord_lo, ord_hi) = if range.start == self.len {
            let last = self.chunks.len() - 1;
            (last, last)
        } else if range.is_empty() {
            let ord = self.ord_for(range.start);
            (ord, ord)
        } else {
            (self.ord_for(range.start), self.ord_for(range.end - 1))
        };
        let span_start = self.chunk_starts[ord_lo];
        let span_end = self.chunk_starts[ord_hi + 1];
        let prefix_len = range.start - span_start;
        let suffix_start_in_hi = range.end - self.chunk_starts[ord_hi];
        let suffix_len = span_end - range.end;
        let combined_len = prefix_len + replacement.len() + suffix_len;

        if ord_lo == ord_hi && combined_len > 0 && combined_len <= CHUNK_MAX {
            let local_start = range.start - span_start;
            let local_end = range.end - span_start;
            let len_delta = replacement.len() as isize - range.len() as isize;
            self.chunks[ord_lo].splice(local_start..local_end, replacement);
            let new_sum: f64 = self.chunks[ord_lo].iter().copied().sum();
            let sum_delta = new_sum - self.chunk_sums[ord_lo];
            self.chunk_sums[ord_lo] = new_sum;
            self.add_block_delta(ord_lo, sum_delta);
            if len_delta != 0 {
                for s in &mut self.chunk_starts[ord_lo + 1..] {
                    *s = s.checked_add_signed(len_delta).expect("Fenwick length overflow");
                }
                self.len = self.len.checked_add_signed(len_delta).expect("Fenwick length overflow");
            }
            return;
        }

        let prefix = self.chunks[ord_lo][..prefix_len].to_vec();
        let suffix = self.chunks[ord_hi][suffix_start_in_hi..].to_vec();
        let mut new_chunks = Vec::with_capacity(combined_len.div_ceil(CHUNK_TARGET));
        let mut new_sums = Vec::with_capacity(combined_len.div_ceil(CHUNK_TARGET));
        let mut remaining = combined_len;
        let mut iter = prefix.into_iter().chain(replacement).chain(suffix);
        while remaining > 0 {
            let take = if remaining > CHUNK_TARGET && remaining < CHUNK_TARGET + CHUNK_TARGET / 2 {
                remaining
            } else {
                remaining.min(CHUNK_TARGET)
            };
            let mut chunk = Vec::with_capacity(take);
            let mut sum = 0.;
            for v in iter.by_ref().take(take) {
                sum += v;
                chunk.push(v);
            }
            new_chunks.push(chunk);
            new_sums.push(sum);
            remaining -= take;
        }

        self.chunks.splice(ord_lo..=ord_hi, new_chunks);
        self.chunk_sums.splice(ord_lo..=ord_hi, new_sums);
        if self.chunks.is_empty() {
            self.chunk_starts.clear();
            self.block_tree.clear();
            self.len = 0;
            return;
        }
        self.chunk_starts.truncate(ord_lo + 1);
        let mut start = self.chunk_starts[ord_lo];
        for chunk in &self.chunks[ord_lo..] {
            start += chunk.len();
            self.chunk_starts.push(start);
        }
        self.len = start;
        self.rebuild_block_tree();
    }
}

/// Where to scroll a virtual list so its top lands on a target pixel offset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollTarget {
    /// The very end of the list.
    End,
    /// `into` pixels below the top of item `item_ix`.
    At {
        /// Zero-based index of the item at the top of the viewport.
        item_ix: usize,
        /// Pixel offset into `item_ix`.
        into: f32,
    },
}

/// Variable-height virtual list map that can freeze height updates while a scrollbar is dragged.
///
/// Updates smaller than `0.5` px are ignored to prevent sub-pixel thrashing. When frozen via
/// [`freeze(true)`](Self::freeze), incoming height updates are buffered in a pending map and
/// flushed in one pass when thawed via [`freeze(false)`](Self::freeze).
///
/// # Example
///
/// ```
/// use scrollmap::{HeightMap, ScrollTarget};
///
/// let mut map = HeightMap::default();
/// map.reset(vec![40.0, 60.0, 100.0]);
/// assert_eq!(map.max_scroll(80.0), 120.0);
/// assert_eq!(map.scroll_px(1, 15.0), 55.0);
/// assert_eq!(map.scroll_target(80.0, 55.0), ScrollTarget::At { item_ix: 1, into: 15.0 });
/// assert_eq!(map.scroll_target(80.0, 120.0), ScrollTarget::End);
///
/// map.freeze(true);
/// map.set(1, 90.0);
/// assert_eq!(map.sums.total(), 200.0);
/// map.freeze(false);
/// assert_eq!(map.sums.total(), 230.0);
/// ```
#[derive(Debug, Clone, Default)]
pub struct HeightMap {
    /// Underlying Fenwick tree storing the active item heights.
    pub sums: Fenwick,
    frozen: bool,
    // At most one measurement per item, even during a long drag.
    pending: HashMap<usize, f64>,
}

impl HeightMap {
    /// Replace all heights and clear any pending frozen updates.
    pub fn reset(&mut self, values: Vec<f64>) {
        self.reset_from_slice(&values);
    }

    /// Refill the existing chunks from borrowed heights, clearing pending
    /// measurements. Accepts both `f32` layout snapshots and `f64` measurements
    /// without allocating an intermediate document-sized conversion buffer.
    pub fn reset_from_slice<T: Copy + Into<f64>>(&mut self, values: &[T]) {
        self.sums.reset_from_slice(values);
        self.pending.clear();
    }

    /// Replace a contiguous run of display items.
    ///
    /// Equal-length replacements only touch those Fenwick entries. Otherwise rebuilds the index,
    /// keeping untouched heights and remapping any pending frozen measurements so they stay
    /// attached to their original items across the splice.
    pub fn splice(&mut self, range: Range<usize>, replacement: Vec<f64>) {
        if range.len() == replacement.len() {
            for (i, value) in range.zip(replacement) {
                self.set(i, value);
            }
            return;
        }
        if !self.pending.is_empty() {
            self.pending = self
                .pending
                .drain()
                .filter_map(|(i, value)| {
                    if i < range.start {
                        Some((i, value))
                    } else if i >= range.end {
                        Some((range.start + replacement.len() + (i - range.end), value))
                    } else {
                        None
                    }
                })
                .collect();
        }
        self.sums.splice(range, replacement);
    }

    /// Record a height for item `i`.
    ///
    /// Sub-half-pixel deltas (`< 0.5`) are ignored. While frozen, changes are queued until
    /// [`freeze(false)`](Self::freeze).
    pub fn set(&mut self, i: usize, value: f64) {
        let changed = (self.sums.get(i) - value).abs() >= 0.5;
        if self.frozen {
            if changed {
                self.pending.insert(i, value);
            } else {
                self.pending.remove(&i);
            }
        } else if changed {
            self.sums.set(i, value);
        }
    }

    /// Returns `true` if height updates are currently buffered.
    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// Freeze or thaw height updates. Thawing flushes all buffered updates into [`sums`](Self::sums).
    pub fn freeze(&mut self, on: bool) {
        self.frozen = on;
        if !on {
            for (i, value) in std::mem::take(&mut self.pending) {
                self.sums.set(i, value);
            }
        }
    }

    /// Pixels above the viewport's top, given the list's top item and the offset into it.
    pub fn scroll_px(&self, item_ix: usize, offset_in_item: f32) -> f64 {
        (self.sums.prefix(item_ix) + f64::from(offset_in_item)).max(0.)
    }

    /// Maximum scrollable offset for a viewport of height `viewport_height`.
    pub fn max_scroll(&self, viewport_height: f64) -> f64 {
        (self.sums.total() - viewport_height).max(0.)
    }

    /// Resolve a desired document-space top pixel offset into a [`ScrollTarget`].
    pub fn scroll_target(&self, viewport_height: f64, top_px: f64) -> ScrollTarget {
        let max = self.max_scroll(viewport_height);
        let top_px = top_px.clamp(0., max);
        if top_px == 0. {
            return ScrollTarget::At { item_ix: 0, into: 0. };
        }
        if top_px == max {
            return ScrollTarget::End;
        }
        let (item_ix, into) = self.sums.find(top_px);
        ScrollTarget::At { item_ix, into: into as f32 }
    }
}

/// Count how many visual lines `text` occupies when wrapped into `width` pixels using per-char
/// advances supplied by `advance`.
///
/// Wraps at whitespace and CJK character boundaries, breaks overlong words across lines, honors
/// explicit `\n` line breaks, and always returns at least `1`.
///
/// # Example
///
/// ```
/// use scrollmap::wrap_lines;
///
/// assert_eq!(wrap_lines("hello world", 11.0, |_| 1.0), 1);
/// assert_eq!(wrap_lines("hello world", 8.0, |_| 1.0), 2);
/// assert_eq!(wrap_lines("一二三四五", 3.0, |_| 1.0), 2);
/// assert_eq!(wrap_lines("line 1\nline 2", 40.0, |_| 1.0), 2);
/// ```
pub fn wrap_lines(text: &str, width: f32, mut advance: impl FnMut(char) -> f32) -> usize {
    let width = width.max(0.);
    let (mut lines, mut x) = (1usize, 0f32);
    // Track how the word would split on a fresh line as we read it.
    // Even a document-sized unbroken word needs constant scratch space.
    struct Word {
        full: f32,
        tail: f32,
        breaks: usize,
    }
    let mut pending: Option<Word> = None;
    let place = |pending: &mut Option<Word>, lines: &mut usize, x: &mut f32| {
        let Some(word) = pending.take() else { return };
        if *x > 0. && *x + word.full > width {
            *lines += 1;
            *x = 0.;
        }
        if word.full > width {
            *lines += word.breaks;
            *x = word.tail;
        } else {
            *x += word.full;
        }
    };
    for ch in text.chars() {
        if ch == '\n' {
            place(&mut pending, &mut lines, &mut x);
            lines += 1;
            x = 0.;
            continue;
        }
        let w = advance(ch);
        if ch.is_whitespace() {
            place(&mut pending, &mut lines, &mut x);
            x += w;
        } else if is_cjk(ch) {
            place(&mut pending, &mut lines, &mut x);
            if x > 0. && x + w > width {
                lines += 1;
                x = 0.;
            }
            x += w;
        } else {
            let word = pending.get_or_insert(Word { full: 0., tail: if x > 0. { 0. } else { x }, breaks: 0 });
            word.full += w;
            if w > 0. && word.tail > 0. && word.tail + w > width {
                word.breaks += 1;
                word.tail = 0.;
            }
            word.tail += w;
        }
    }
    place(&mut pending, &mut lines, &mut x);
    lines
}

fn is_cjk(ch: char) -> bool {
    matches!(ch as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fenwick_sums_finds_and_updates() {
        let mut f = Fenwick::new(vec![10., 20., 30., 40.]);
        assert_eq!((f.prefix(0), f.prefix(2), f.total()), (0., 30., 100.));
        assert_eq!(f.find(0.), (0, 0.));
        assert_eq!(f.find(35.), (2, 5.));
        assert_eq!(f.find(99.), (3, 39.));
        assert_eq!(f.find(500.), (3, 40.));
        f.set(1, 5.);
        assert_eq!((f.prefix(2), f.total()), (15., 85.));
        assert_eq!(f.find(16.), (2, 1.));
        let values: Vec<f64> = (0..1000).map(|i| (i % 7) as f64 * 3. + 1.).collect();
        let f = Fenwick::new(values.clone());
        for i in [0, 1, 17, 500, 999, 1000] {
            assert_eq!(f.prefix(i), values[..i].iter().sum::<f64>());
        }
        let (i, into) = f.find(values[..321].iter().sum::<f64>() + 0.5);
        assert_eq!((i, into), (321, 0.5));
    }

    #[test]
    fn borrowed_estimates_reuse_chunks_and_clear_frozen_measurements() {
        let mut map = HeightMap::default();
        map.reset_from_slice(&[17.5_f32; 900]);
        let storage = map.sums.chunks[0].as_ptr();
        map.freeze(true);
        map.set(512, 500.);
        map.reset_from_slice(&[21.25_f32; 800]);
        assert_eq!(storage, map.sums.chunks[0].as_ptr());
        map.freeze(false);
        assert_eq!(map.sums.total(), 800. * 21.25);
        assert_eq!(map.sums.find(512. * 21.25), (512, 0.));
        map.reset_from_slice::<f32>(&[]);
        assert_eq!(map.sums.total(), 0.);
        map.reset_from_slice(&[13.5_f64; 810]);
        assert_eq!(map.sums.prefix(809), 809. * 13.5);
    }

    #[test]
    fn variable_advances_wrap_a_long_word_from_a_fresh_line() {
        let mut calls = 0;
        let lines = wrap_lines("a abcd界\ne", 5., |ch| {
            calls += 1;
            if ch == 'c' {
                6.
            } else {
                1.
            }
        });
        // "a " / "ab" / "c" / "d界" / "e"
        assert_eq!(lines, 5);
        assert_eq!(calls, 8);
        assert_eq!(wrap_lines(&"w".repeat(100_000), 100., |_| 1.), 1000);
    }

    #[test]
    fn wrapping_breaks_at_spaces_cjk_and_long_words() {
        let one = |_| 1.;
        assert_eq!(wrap_lines("", 10., one), 1);
        assert_eq!(wrap_lines("aaaa bbbb", 9., one), 1);
        assert_eq!(wrap_lines("aaaa bbbb", 8., one), 2);
        assert_eq!(wrap_lines("aaaa ", 4., one), 1);
        assert_eq!(wrap_lines("aaaaaaaaaa", 4., one), 3);
        assert_eq!(wrap_lines("一二三四五六七", 3., one), 3);
        assert_eq!(wrap_lines("a\nb", 10., one), 2);
    }

    #[test]
    fn frozen_map_holds_still_until_released() {
        let mut m = HeightMap::default();
        m.reset(vec![10., 10., 10.]);
        m.freeze(true);
        m.set(1, 40.);
        m.set(1, 50.);
        m.set(2, 80.);
        m.set(2, 10.);
        assert_eq!(m.sums.total(), 30.);
        assert_eq!(m.pending.len(), 1);
        m.freeze(false);
        assert_eq!(m.sums.total(), 70.);
    }

    #[test]
    fn splicing_frozen_rows_keeps_measurements_with_their_original_items() {
        let mut m = HeightMap::default();
        m.reset(vec![10., 20., 30., 40., 50.]);
        m.freeze(true);
        for i in 0..m.sums.len() {
            m.set(i, m.sums.get(i) + 1.);
        }
        let values = |m: &HeightMap| (0..m.sums.len()).map(|i| m.sums.get(i)).collect::<Vec<_>>();
        m.splice(1..3, vec![80.]);
        assert_eq!(values(&m), [10., 80., 40., 50.]);
        m.splice(1..1, vec![21., 31.]);
        m.splice(4..5, vec![60.]);
        assert_eq!(values(&m), [10., 21., 31., 80., 40., 50.]);
        m.freeze(false);
        assert_eq!(values(&m), [11., 21., 31., 80., 60., 51.]);
        assert_eq!(m.sums.total(), 254.);
    }

    #[test]
    fn chunked_fenwick_splice_matches_naive_oracle_across_random_ops() {
        let mut seed = 0x5EED_CAFE_1234_5678u64;
        let mut next_u64 = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        let mut oracle: Vec<f64> = (0..1200).map(|i| ((i % 13) as f64) * 2.5 + 10.0).collect();
        let mut fenwick = Fenwick::new(oracle.clone());

        let verify = |f: &Fenwick, o: &[f64]| {
            assert_eq!(f.len(), o.len());
            assert_eq!(f.is_empty(), o.is_empty());
            let total: f64 = o.iter().copied().sum();
            assert!((f.total() - total).abs() < 1e-6, "total mismatch: {} vs {}", f.total(), total);
            if o.is_empty() {
                assert_eq!(f.find(0.), (0, 0.));
                assert_eq!(f.find(10.), (0, 0.));
                return;
            }
            for idx in [0, 1, 17, 255, 256, 257, o.len() / 2, o.len() - 1, o.len()] {
                let idx = idx.min(o.len());
                let expected: f64 = o[..idx].iter().copied().sum();
                assert!((f.prefix(idx) - expected).abs() < 1e-6, "prefix({idx}) mismatch");
                if idx < o.len() {
                    assert_eq!(f.get(idx), o[idx]);
                }
            }
            // Verify `find` against naive prefix scan at boundary and interior offsets.
            let mut running = 0.0;
            let step = (o.len() / 16).max(1);
            for (i, &h) in o.iter().enumerate() {
                if i % step == 0 && h > 0.0 {
                    let probe = running + h * 0.5;
                    let (found_i, found_into) = f.find(probe);
                    assert_eq!(found_i, i, "find({probe}) index mismatch");
                    assert!((found_into - h * 0.5).abs() < 1e-6, "find({probe}) offset mismatch");
                }
                running += h;
            }
            let first_pos = o.iter().position(|&h| h > 0.0).unwrap_or(o.len() - 1);
            assert_eq!(f.find(-5.0), (first_pos, 0.0));
            let (end_i, end_into) = f.find(total + 100.0);
            assert_eq!((end_i, end_into), (o.len() - 1, o[o.len() - 1]));
        };

        verify(&fenwick, &oracle);

        for op in 0..160 {
            match op % 5 {
                0 => {
                    // Small uneven insert/replace (including head, middle, chunk boundary, tail).
                    let start = (next_u64() as usize) % (oracle.len() + 1);
                    let rem = ((next_u64() as usize) % 20).min(oracle.len() - start);
                    let ins_len = (next_u64() as usize) % 30;
                    let ins: Vec<f64> = (0..ins_len).map(|_| ((next_u64() % 40) as f64) * 1.5).collect();
                    oracle.splice(start..start + rem, ins.clone());
                    fenwick.splice(start..start + rem, ins);
                }
                1 => {
                    // Large multi-chunk splice (> CHUNK_MAX).
                    let start = (next_u64() as usize) % (oracle.len() + 1);
                    let rem = ((next_u64() as usize) % 600).min(oracle.len() - start);
                    let ins_len = (next_u64() as usize) % 700;
                    let ins: Vec<f64> = (0..ins_len).map(|_| ((next_u64() % 25) as f64) + 12.0).collect();
                    oracle.splice(start..start + rem, ins.clone());
                    fenwick.splice(start..start + rem, ins);
                }
                2 => {
                    // Point updates via `set`.
                    for _ in 0..8 {
                        if !oracle.is_empty() {
                            let i = (next_u64() as usize) % oracle.len();
                            let v = ((next_u64() % 100) as f64) * 0.5;
                            oracle[i] = v;
                            fenwick.set(i, v);
                        }
                    }
                }
                3 => {
                    // Repeated 1-item inserts to force CHUNK_MAX splits.
                    let pos = if oracle.is_empty() { 0 } else { (next_u64() as usize) % oracle.len() };
                    let batch: Vec<f64> = (0..40).map(|k| (k as f64) + 1.0).collect();
                    for v in batch {
                        oracle.insert(pos, v);
                        fenwick.splice(pos..pos, vec![v]);
                    }
                }
                _ => {
                    // Pure deletion (including deleting whole chunks or emptying completely).
                    if !oracle.is_empty() {
                        let start = (next_u64() as usize) % oracle.len();
                        let rem = ((next_u64() as usize) % 320).min(oracle.len() - start);
                        oracle.splice(start..start + rem, std::iter::empty());
                        fenwick.splice(start..start + rem, Vec::new());
                    }
                }
            }
            if op % 8 == 0 {
                verify(&fenwick, &oracle);
            }
        }
        verify(&fenwick, &oracle);

        // Drain to empty and refill from empty.
        let n = oracle.len();
        oracle.clear();
        fenwick.splice(0..n, Vec::new());
        verify(&fenwick, &oracle);
        let refill = vec![0.0, 24.0, 0.0, 36.0];
        oracle.extend_from_slice(&refill);
        fenwick.splice(0..0, refill);
        verify(&fenwick, &oracle);
        assert_eq!(fenwick.find(0.0), (1, 0.0));
        assert_eq!(fenwick.find(24.0), (3, 0.0));
    }

    #[test]
    fn single_row_update_moves_only_that_row_and_the_prefix_after_it() {
        let mut m = HeightMap::default();
        m.reset(vec![0., 20., 20., 20., 40.]);
        m.set(2, 60.);
        assert_eq!((m.sums.prefix(2), m.sums.get(1), m.sums.get(3)), (20., 20., 20.));
        assert_eq!((m.sums.prefix(3), m.sums.total()), (80., 140.));
        m.set(2, 60.2);
        assert_eq!(m.sums.get(2), 60., "sub-half-pixel drift is ignored");
        m.freeze(true);
        m.set(2, 20.);
        assert_eq!(m.sums.total(), 140.);
        m.freeze(false);
        assert_eq!(m.sums.total(), 100.);
    }

    #[test]
    fn scroll_coordinates_retain_fractional_pixels_and_resolve_both_ends() {
        let mut m = HeightMap::default();
        m.reset(vec![0., 32_000_000., 27.5, 60.]);
        let top = m.scroll_px(2, 12.25);
        assert_eq!(top, 32_000_012.25);
        assert_eq!(m.scroll_target(48., top), ScrollTarget::At { item_ix: 2, into: 12.25 });
        assert_eq!(m.scroll_target(48., -1.), ScrollTarget::At { item_ix: 0, into: 0. });
        let max = m.max_scroll(48.);
        assert_eq!(max, 32_000_039.5);
        assert_eq!(m.scroll_target(48., max + 1.), ScrollTarget::End);
        assert_eq!(m.scroll_target(48., max - 0.25), ScrollTarget::At { item_ix: 3, into: 11.75 });
    }

    #[test]
    fn narrow_width_wrapping_wraps_tightly() {
        let one = |_| 1.;
        assert_eq!(wrap_lines("", 0., one), 1);
        assert_eq!(wrap_lines("abcd", 0.5, one), 4);
        assert_eq!(wrap_lines("abcd", 0., one), 4);
        assert_eq!(wrap_lines("abcd", -20., one), 4);
        assert_eq!(wrap_lines("a\nb\nc", -10., one), 3);
        assert_eq!(wrap_lines("一二三", 0.5, one), 3);
        assert_eq!(wrap_lines("a\u{0301}b", 0., |c| if c == '\u{0301}' { 0. } else { 1. }), 2);
    }
}
