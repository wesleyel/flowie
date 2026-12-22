//! A virtual row owns a short run of outline items on large pages. Rune
//! reconciles group keys on reorder, while shaping, measurement, tree items
//! and selection keep their original per-bullet IDs. Keep the leading row or
//! keyed jump target addressable on its own, even after edits above it.
use super::{Metrics, Palette, State, item};
use rune::{El, col};
use std::ops::Range;

#[cfg(test)]
mod tests;

const GROUP: usize = 16;
const THRESHOLD: usize = 2048;
const FOCUS: usize = 96;
// Keep the first screens addressable across trips to a distant item.
// Returning to the page start does not evict the previous destination.
const HEAD: usize = 256;

#[derive(Clone, Copy, Default, Hash, PartialEq, Eq)]
pub(super) struct Bands {
    start: usize,
    end: usize,
    len: usize,
}

impl Bands {
    fn new(len: usize, pin: usize) -> Self {
        if len < THRESHOLD {
            return Self { start: 0, end: len, len };
        }
        let start = pin.clamp(HEAD, len - 1) / GROUP * GROUP;
        let end = (start + FOCUS).min(len);
        Self { start, end, len }
    }
    pub(super) fn ensure(&mut self, len: usize) {
        if len != self.len {
            *self = Self::new(len, self.start);
        }
    }

    /// A moving window of singletons preserves exact row identity both
    /// for direct jumps and for anchoring a wheel-scrolled viewport.
    pub(super) fn pin(&mut self, len: usize, at: usize) -> bool {
        self.ensure(len);
        if at < HEAD || (self.start..self.end).contains(&at) {
            return false;
        }
        *self = Self::new(len, at.saturating_sub(FOCUS / 2));
        true
    }
    pub(super) fn count(self) -> usize {
        if self.len < THRESHOLD {
            return self.len;
        }
        HEAD + (self.start - HEAD) / GROUP + (self.end - self.start) + (self.len - self.end).div_ceil(GROUP)
    }
    pub(super) fn version(self) -> Option<Self> {
        (self.len >= THRESHOLD).then_some(self)
    }
    pub(super) fn range(self, i: usize) -> Range<usize> {
        if self.len < THRESHOLD || i < HEAD {
            return i..i + 1;
        }
        let head = HEAD + (self.start - HEAD) / GROUP;
        if i < head {
            let start = HEAD + (i - HEAD) * GROUP;
            return start..start + GROUP;
        }
        let j = i - head + self.start;
        if j < self.end {
            return j..j + 1;
        }
        let start = self.end + (j - self.end) * GROUP;
        start..(start + GROUP).min(self.len)
    }
    pub(super) fn build(self, s: &State, p: Palette, m: Metrics, i: usize) -> El {
        let mut row = col().w_full();
        for j in self.range(i) {
            row = row.child(item(s, &s.rows[j], p, m, j));
        }
        row
    }
}
impl State {
    pub(super) fn pin_row(&self, id: &str) {
        if self.rows.len() >= THRESHOLD
            && let Some(&at) = self.row_by_id.get(id)
        {
            self.heights.pin(self.rows.len(), at);
        }
    }
}
