//! Rune owns scrolling, mounting and text layout. The map converts measured
//! window positions to (row, offset) for navigation, including rows whose
//! heights first became known while scrolling. Only mounted rows are shaped.
use super::{BranchInfo, Grid, Metrics, RowView, State, row_layout, scaled};
use rune::{ScrollAnchor, TextStyle, Tx};
use scrollmap::{HeightMap, wrap_lines};
use std::cell::RefCell;

#[derive(Default)]
pub(crate) struct Heights(RefCell<Index>);

#[derive(Default)]
struct Index {
    map: HeightMap,
    // Rune's known extents must stay fixed within a version. Its own mounted
    // measurements supersede these values until the corresponding seed changes.
    seeds: Vec<f32>,
    bands: super::bands::Bands,
    keys: u64,
    version: u64,
    style: Option<(Grid, f32, bool)>,
    // Unchanged ends bracketing a structural edit, in the old and new lists.
    keep: Option<(usize, usize)>,
    dirty: Vec<usize>,
    viewport: f32,
    viewport_height: f32,
    sample: Option<(usize, f32)>,
}

impl Heights {
    /// Called before the old projection is dropped. Compare existing rows
    /// directly rather than hashing or retaining a second copy of the text.
    pub(crate) fn project(&mut self, before: &[RowView], old: &[BranchInfo], after: &[RowView], new: &[BranchInfo]) {
        let index = self.0.get_mut();
        if index.style.is_none() {
            return;
        }
        let same = |i: usize, j: usize| before[i] == after[j] && old[i].tasks == new[j].tasks && old[i].checked == new[j].checked;
        let n = before.len().min(after.len());
        let first = (0..n).take_while(|&i| same(i, i)).count();
        // A heading moving into or out of slot zero gains/loses its top gap.
        let last = (1..=n.saturating_sub(first.max(1))).take_while(|&k| same(before.len() - k, after.len() - k)).count();
        // Rune can extend its virtual list in place for a pure append. A
        // content-only redraw (e.g. paging a query) needn't rescan keys.
        let end = if before.len() == after.len() { n - last } else { n };
        let rekey = after.len() < before.len() || (first..end).any(|i| before[i].node != after[i].node);
        self.splice(before.len(), after.len(), first, last, rekey);
    }

    pub(super) fn splice(&mut self, before: usize, after: usize, mut first: usize, mut last: usize, rekey: bool) {
        let index = self.0.get_mut();
        if index.style.is_none() {
            return;
        }
        debug_assert!(first + last <= before.min(after));
        if let Some((i, y)) = index.sample {
            let target = if i < first {
                Some(i)
            } else if i >= before - last {
                Some(after - (before - i))
            } else {
                None
            };
            if let Some(at) = target {
                index.bands.pin(after, at);
            }
            index.sample = target.map(|at| (at, y));
        }
        if rekey {
            index.keys = index.keys.wrapping_add(1);
        }
        for i in index.dirty.drain(..) {
            first = first.min(i);
            last = last.min(before.saturating_sub(i + 1));
        }
        if let Some((a, b)) = index.keep {
            first = first.min(a);
            last = last.min(b);
        }
        index.keep = Some((first, last));
    }

    pub(crate) fn changed(&mut self, i: usize) {
        let index = self.0.get_mut();
        if index.style.is_none() {
            return;
        }
        let dirty = &mut index.dirty;
        if dirty.last() != Some(&i) {
            dirty.push(i);
        }
    }

    /// No scan on scroll, hover, selection or ordinary typing. Fold/insert/delete
    /// splice the affected range. Width and typography changes reflow the page.
    pub(super) fn prepare(&self, s: &State, m: Metrics, grid: Grid) -> (u64, u64) {
        let mut index = self.0.borrow_mut();
        let index = &mut *index;
        let style = (grid, s.prefs.font_size, s.prefs.compact);
        let body = scaled(s.prefs.font_size, super::BASE, 24., 400.);
        let base = super::row_height(&s.prefs, body.line_height).max(if m.touch { 44. } else { 0. });
        let height = |i: usize| {
            let row = &s.rows[i];
            if let Some(units) = row.width.units() {
                let available = grid.body_width(row.depth);
                // Parent rows can retain their text width through folding
                // and search. Their count or task summary still takes room.
                let summary =
                    if row.has_children { super::summary_space(s, row, i, m, available).map_or(0., |(_, width)| width) } else { 0. };
                let cells = (available - summary) / body.size;
                base + ((units / cells).ceil().max(1.) - 1.) * body.line_height
            } else {
                estimate(s, row, m, grid, i)
            }
        };
        let keep = index.keep.take();
        if index.style != Some(style) || keep == Some((0, 0)) && !index.seeds.is_empty() {
            // Same-length full replacements would otherwise call Fenwick::set
            // on every row. Bulk construction is linear.
            index.style = Some(style);
            index.seeds.clear();
            index.seeds.extend((0..s.rows.len()).map(height));
            index.map.reset_from_slice(&index.seeds);
            index.version = index.version.wrapping_add(1);
            index.dirty.clear();
        } else if let Some((first, last)) = keep {
            let old = first..index.seeds.len() - last;
            let new = first..s.rows.len() - last;
            if old.is_empty() && old.start == index.seeds.len() {
                // With a stable prefix version Rune asks only for new heights.
                let start = old.start;
                index.seeds.extend(new.map(height));
                if index.seeds.len() > start {
                    index.map.splice(old, index.seeds[start..].iter().map(|&h| f64::from(h)).collect());
                }
            } else if !old.is_empty() || !new.is_empty() {
                let heights: Vec<_> = new.map(height).collect();
                index.map.splice(old.clone(), heights.iter().map(|&h| f64::from(h)).collect());
                index.seeds.splice(old, heights);
                index.version = index.version.wrapping_add(1);
            }
        }
        for i in index.dirty.drain(..) {
            let Some(r) = s.rows.get(i) else { continue };
            // The live editor always has a real measurement. Only republish
            // when an offscreen alias acquires a different estimated height.
            if s.editing.as_ref() == Some(&r.id) {
                continue;
            }
            let h = height(i);
            if index.seeds[i] != h {
                index.seeds[i] = h;
                index.map.set(i, f64::from(h));
                index.version = index.version.wrapping_add(1);
            }
        }
        (index.keys, index.version)
    }

    pub(super) fn sum(&self, range: std::ops::Range<usize>) -> f32 {
        self.0.borrow().seeds[range].iter().sum()
    }
    pub(super) fn bands(&self, len: usize) -> super::bands::Bands {
        let mut index = self.0.borrow_mut();
        index.bands.ensure(len);
        index.bands
    }

    pub(super) fn pin(&self, len: usize, at: usize) {
        self.0.borrow_mut().bands.pin(len, at);
    }

    #[cfg(test)]
    pub(super) fn seed(&self, i: usize) -> f32 {
        self.0.borrow().seeds[i]
    }

    pub(super) fn measured(&mut self, i: usize, y: f32, height: f32) -> bool {
        let index = self.0.get_mut();
        if index.keep.is_none() && i < index.seeds.len() && y.is_finite() && height.is_finite() && height > 0. {
            index.map.set(i, f64::from(height));
            // A focused but off-screen editor can be kept alive far from the
            // viewport. Prefer the leading visible row over that distant origin.
            let leading = y <= index.viewport && y + height > index.viewport;
            let outside = i == 0 && y > index.viewport || i + 1 == index.seeds.len() && y + height <= index.viewport;
            if leading || outside || index.sample.is_none_or(|(row, _)| row == i) {
                index.sample = Some((i, y));
            }
            if leading {
                return index.bands.pin(index.seeds.len(), i);
            }
        }
        false
    }

    pub(super) fn viewport(&mut self, y: f32, height: f32) {
        let index = self.0.get_mut();
        index.viewport = y;
        index.viewport_height = height;
    }

    /// PageUp/Down move by viewport height, even through wrapped notes and
    /// images. A single row taller than the viewport must not trap selection.
    pub(crate) fn page_target(&self, current: usize, down: bool) -> Option<usize> {
        let index = self.0.borrow();
        let sums = &index.map.sums;
        if index.keep.is_some() || current >= sums.len() || index.viewport_height <= 0. {
            return None;
        }
        let step = f64::from(index.viewport_height);
        let (target, _) = sums.find(sums.prefix(current) + if down { step } else { -step });
        Some(if down { target.max(current + 1).min(sums.len() - 1) } else { target.min(current.saturating_sub(1)) })
    }

    pub(crate) fn anchor(&self, s: &State) -> Option<ScrollAnchor> {
        if s.trash || s.page_scroll <= 0. {
            return None;
        }
        let index = self.0.borrow();
        if index.keep.is_some() {
            return None;
        }
        let (sample, y) = index.sample?;
        let sums = &index.map.sums;
        // A nearby measured origin also works with page titles, notes, filter
        // banners and rebased virtual coordinates beyond f32 pixel precision.
        let top = sums.prefix(sample) + f64::from(index.viewport - y);
        if top < 0. || top >= sums.total() {
            return None;
        }
        let (i, offset) = sums.find(top);
        Some(ScrollAnchor::new(s.rows.get(i)?.id.clone(), offset))
    }
}

impl State {
    pub(crate) fn restore_scroll(&mut self, scroll: f32, anchor: Option<ScrollAnchor>, tx: &mut Tx) {
        self.page_scroll = scroll;
        if let Some(mut anchor) = anchor.filter(|a| self.row_by_id.contains_key(&a.key)) {
            anchor.key = self.row_key(&anchor.key);
            tx.scroll_to_anchor(anchor);
        } else {
            tx.scroll_to_instant("page-scroll", 0., scroll);
        }
    }
}

/// Half-em counts for simple paragraphs fit in the row's existing padding.
/// Long text, code, queries, images and notes keep the full
/// estimator. Mounted rows always use the measured Rune layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Width(u8);

impl Width {
    pub(super) const OTHER: Self = Self(u8::MAX);

    pub(super) fn plain(text: &str) -> Self {
        if text.len() >= 2 * usize::from(u8::MAX)
            || text.as_bytes().contains(&b'\t')
            || text.as_bytes().contains(&b'\n')
            || text.trim_start().starts_with("{{")
        {
            return Self::OTHER;
        }
        let (wide, narrow) = counts(text);
        Self(u8::try_from(2 * wide + narrow).unwrap_or(u8::MAX))
    }

    fn units(self) -> Option<f32> {
        (self != Self::OTHER).then_some(f32::from(self.0) * 0.5)
    }
}

fn counts(raw: &str) -> (usize, usize) {
    if raw.is_ascii() {
        return (0, raw.len());
    }
    // Two continuation bytes per CJK character estimate the wide portion
    // of mixed text. Cap at the scalar count for non-BMP scripts and emoji.
    let chars = raw.chars().count();
    let wide = ((raw.len() - chars) / 2).min(chars);
    (wide, chars - wide)
}

fn lines(raw: &str, width: f32, style: TextStyle, code: bool) -> f32 {
    let width = width.max(1.);
    if !raw.as_bytes().contains(&b'\n') && !raw.as_bytes().contains(&b'\t') {
        let cells = width / style.size;
        if raw.len() as f32 <= cells {
            return 1.;
        }
        // Rune will replace this estimate with shaped line boxes on mount.
        // Do not tokenize entire hidden paragraphs on every fold or filter.
        let (wide, narrow) = counts(raw);
        let units = wide as f32 + narrow as f32 * if code { 0.60 } else { 0.50 };
        return (units / cells).ceil().max(1.);
    }
    // Keep explicit line breaks, indentation and tabs in notes and code.
    wrap_lines(raw, width, |ch| {
        let em = match ch {
            '\t' => 2.,
            c if !c.is_ascii() => 1.,
            _ if code => 0.6,
            ' ' | 'i' | 'l' | '.' | ',' => 0.3,
            'm' | 'w' | 'M' | 'W' => 0.85,
            _ => 0.54,
        };
        style.size * em
    }) as f32
}

fn estimate(s: &State, r: &RowView, m: Metrics, grid: Grid, i: usize) -> f32 {
    let size = s.prefs.font_size;
    let code = r.kind == "code";
    let query = !code && flowie_core::markup::parse_inline_query(&r.text).is_some();
    let layout = row_layout(s, r, m, grid, i, query);
    let mut h = layout.section_gap + layout.h;
    if !query {
        let font = layout.font;
        h += (lines(&r.text, layout.room, font, code) - 1.) * font.line_height;
    }
    if !r.note.is_empty() {
        let font = scaled(size, 13., 20., 400.);
        h += 2. + lines(&r.note, layout.room, font, false) * font.line_height;
    }
    if let Some(info) = &r.image {
        let picture = if cfg!(target_family = "wasm") || info.path.is_some() && s.doc.ws.image_dir.is_some() {
            crate::picture::bounds(info.width, info.height, layout.room).1
        } else {
            44.
        };
        h += picture + 6.;
    }
    h
}

#[cfg(test)]
mod tests;
