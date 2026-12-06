//! Row-height bookkeeping for the virtualized outline list: prefix sums, a height map that can
//! hold still while the scrollbar is dragged, row cache keys, and word-wrap line counting. Pure
//! numbers, no UI types, so the arithmetic is tested without GPUI.

use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};

use flowie_core::BlockKind;

#[derive(Default)]
/// Prefix sums over row heights with point updates and offset lookup.
pub struct Fenwick {
    tree: Vec<f64>,
    values: Vec<f64>,
}

impl Fenwick {
    pub fn new(values: Vec<f64>) -> Fenwick {
        let mut tree = values.clone();
        for i in 0..tree.len() {
            let j = i | (i + 1);
            if j < tree.len() {
                tree[j] += tree[i];
            }
        }
        Fenwick { tree, values }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, i: usize) -> f64 {
        self.values.get(i).copied().unwrap_or(0.)
    }

    pub fn set(&mut self, i: usize, value: f64) {
        let Some(old) = self.values.get_mut(i) else { return };
        let delta = value - *old;
        *old = value;
        let mut j = i;
        while j < self.tree.len() {
            self.tree[j] += delta;
            j |= j + 1;
        }
    }

    pub fn prefix(&self, i: usize) -> f64 {
        let mut sum = 0.;
        let mut j = i.min(self.tree.len());
        while j > 0 {
            sum += self.tree[j - 1];
            j &= j - 1;
        }
        sum
    }

    pub fn total(&self) -> f64 {
        self.prefix(self.len())
    }

    pub fn find(&self, y: f64) -> (usize, f64) {
        if self.is_empty() {
            return (0, 0.);
        }
        let (mut i, mut rest) = (0usize, y.max(0.));
        let mut step = self.len().next_power_of_two();
        while step > 0 {
            let next = i + step;
            if next <= self.len() && self.tree[next - 1] <= rest {
                i = next;
                rest -= self.tree[next - 1];
            }
            step /= 2;
        }
        if i >= self.len() {
            (self.len() - 1, self.get(self.len() - 1))
        } else {
            (i, rest)
        }
    }
}

/// Where to scroll a list so its top lands on a pixel offset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollTarget {
    /// The very end of the list.
    End,
    /// `into` pixels below the top of item `item_ix`.
    At { item_ix: usize, into: f32 },
}

#[derive(Default)]
pub struct HeightMap {
    pub sums: Fenwick,
    frozen: bool,
    // At most one measurement per item, even during a long drag.
    pending: HashMap<usize, f64>,
}

impl HeightMap {
    pub fn reset(&mut self, values: Vec<f64>) {
        self.sums = Fenwick::new(values);
        self.pending.clear();
    }

    /// Replace a contiguous run of display items. Equal-length replacements only touch those
    /// Fenwick entries. Otherwise rebuild the index, keeping untouched heights and any pending
    /// measurements attached to their original items across the splice.
    pub fn splice(&mut self, range: std::ops::Range<usize>, replacement: Vec<f64>) {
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
        let mut values = std::mem::take(&mut self.sums.values);
        values.splice(range, replacement);
        self.sums = Fenwick::new(values);
    }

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

    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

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

    pub fn max_scroll(&self, viewport_height: f64) -> f64 {
        (self.sums.total() - viewport_height).max(0.)
    }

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

pub fn wrap_lines(text: &str, width: f32, mut advance: impl FnMut(char) -> f32) -> usize {
    let width = width.max(0.);
    let (mut lines, mut x) = (1usize, 0f32);
    let (mut word, mut word_w) = (Vec::new(), 0f32);
    let place = |word: &mut Vec<f32>, word_w: &mut f32, lines: &mut usize, x: &mut f32| {
        if word.is_empty() {
            return;
        }
        if *x > 0. && *x + *word_w > width {
            *lines += 1;
            *x = 0.;
        }
        if *word_w > width {
            for &w in word.iter() {
                if w > 0. && *x > 0. && *x + w > width {
                    *lines += 1;
                    *x = 0.;
                }
                *x += w;
            }
        } else {
            *x += *word_w;
        }
        word.clear();
        *word_w = 0.;
    };
    for ch in text.chars() {
        if ch == '\n' {
            place(&mut word, &mut word_w, &mut lines, &mut x);
            lines += 1;
            x = 0.;
            continue;
        }
        let w = advance(ch);
        if ch.is_whitespace() {
            place(&mut word, &mut word_w, &mut lines, &mut x);
            x += w;
        } else if is_cjk(ch) {
            place(&mut word, &mut word_w, &mut lines, &mut x);
            word.push(w);
            word_w = w;
            place(&mut word, &mut word_w, &mut lines, &mut x);
        } else {
            word.push(w);
            word_w += w;
        }
    }
    place(&mut word, &mut word_w, &mut lines, &mut x);
    lines
}

fn is_cjk(ch: char) -> bool {
    matches!(ch as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowKey {
    content: u64,
    image_box: Option<(u32, u32)>,
    kind: BlockKind,
    pub depth: u16,
    column: u32,
    extra: u64,
}

impl RowKey {
    pub fn new(text: &str, note: &str, image: &str, image_box: Option<(f32, f32)>, kind: BlockKind, depth: u16, column: f32) -> Self {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        note.hash(&mut h);
        image.hash(&mut h);
        Self {
            content: h.finish(),
            image_box: image_box.map(|(w, h)| (w.to_bits(), h.to_bits())),
            kind,
            depth,
            column: column.to_bits(),
            extra: 0,
        }
    }

    pub fn with_extra(mut self, extra: u64) -> Self {
        self.extra = extra;
        self
    }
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
        m.splice(1..3, vec![80.]);
        assert_eq!(m.sums.values, [10., 80., 40., 50.]);
        m.splice(1..1, vec![21., 31.]);
        m.splice(4..5, vec![60.]);
        assert_eq!(m.sums.values, [10., 21., 31., 80., 40., 50.]);
        m.freeze(false);
        assert_eq!(m.sums.values, [11., 21., 31., 80., 60., 51.]);
        assert_eq!(m.sums.total(), 254.);
    }

    #[test]
    fn row_key_invalidates_on_same_length_text_newline_note_and_image_changes() {
        let base = RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 600.);
        assert_eq!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 600.));
        assert_ne!(base, RowKey::new("mmmm", "aaaa", "", None, BlockKind::Bullet, 0, 600.));
        let one_line = RowKey::new("ab cd", "", "", None, BlockKind::Bullet, 0, 600.);
        assert_ne!(one_line, RowKey::new("ab\ncd", "", "", None, BlockKind::Bullet, 0, 600.));
        assert_ne!(base, RowKey::new("iiii", "a\nbb", "", None, BlockKind::Bullet, 0, 600.));
        let with_img = RowKey::new("iiii", "aaaa", "img1", Some((560., 216.)), BlockKind::Image, 0, 600.);
        let loaded_img = RowKey::new("iiii", "aaaa", "img1", Some((200., 100.)), BlockKind::Image, 0, 600.);
        let swapped_img = RowKey::new("iiii", "aaaa", "img2", Some((200., 100.)), BlockKind::Image, 0, 600.);
        assert_ne!(with_img, loaded_img);
        assert_ne!(loaded_img, swapped_img);
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Code, 0, 600.));
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 1, 600.));
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 640.));
        assert_ne!(base, base.with_extra(42));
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
