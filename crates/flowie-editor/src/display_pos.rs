//! The display-row position index: finds a bullet's display row without scanning the page.

use std::cell::{Cell, RefCell};
use std::ops::Range;

use flowie_core::{DisplayRow, NodeId, NodeIdMap};

/// Above this many display rows a splice drops the index and rebuilds it on demand.
pub const LAZY_DISPLAY_POS_THRESHOLD: usize = 4096;
const CHUNK_TARGET: usize = 256;
const CHUNK_MAX: usize = 512;
const MAX_FAST_HINT_SPAN: usize = 64;

struct PosIndex {
    map: NodeIdMap<(u32, u16)>,
    chunks: Vec<Vec<NodeId>>,
    free_chunks: Vec<u32>,
    order: Vec<u32>,
    id_to_ord: Vec<u32>,
    chunk_starts: Vec<usize>,
}

impl Default for PosIndex {
    fn default() -> Self {
        Self {
            map: NodeIdMap::default(),
            chunks: Vec::new(),
            free_chunks: Vec::new(),
            order: Vec::new(),
            id_to_ord: Vec::new(),
            chunk_starts: vec![0],
        }
    }
}

impl PosIndex {
    fn clear_keep_capacity(&mut self) {
        self.map.clear();
        self.chunks.clear();
        self.free_chunks.clear();
        self.order.clear();
        self.id_to_ord.clear();
        self.chunk_starts.clear();
        self.chunk_starts.push(0);
    }

    fn alloc_chunk(&mut self, cap: usize) -> u32 {
        if let Some(cid) = self.free_chunks.pop() {
            let c = &mut self.chunks[cid as usize];
            c.clear();
            c.reserve(cap);
            cid
        } else {
            let cid = self.chunks.len() as u32;
            self.chunks.push(Vec::with_capacity(cap));
            self.id_to_ord.push(0);
            cid
        }
    }

    #[inline]
    fn insert_map_entry(&mut self, id: NodeId, leaving: bool, cid: u32, off: u16) {
        if !leaving {
            self.map.insert(id, (cid, off));
        } else {
            self.map.entry(id).or_insert((cid, off));
        }
    }

    #[inline]
    fn pos_of(&self, id: NodeId) -> Option<usize> {
        let &(cid, off) = self.map.get(&id)?;
        let ord = self.id_to_ord[cid as usize] as usize;
        Some(self.chunk_starts[ord] + off as usize)
    }

    #[inline]
    fn ord_for_display_ix(&self, d_ix: usize) -> usize {
        self.chunk_starts.partition_point(|&s| s <= d_ix) - 1
    }

    fn build_from_slices(&mut self, slices: &[&[DisplayRow]], total_len: usize) {
        self.clear_keep_capacity();
        if total_len == 0 {
            return;
        }
        self.map.reserve(total_len);
        let num_chunks = total_len.div_ceil(CHUNK_TARGET);
        self.chunks.reserve(num_chunks);
        self.order.reserve(num_chunks);
        self.id_to_ord.reserve(num_chunks);
        self.chunk_starts.reserve(num_chunks + 1);

        let mut cur_cid = self.alloc_chunk(CHUNK_TARGET.min(total_len));
        let mut cur_start = 0usize;
        for &slice in slices {
            for d in slice {
                if self.chunks[cur_cid as usize].len() == CHUNK_TARGET {
                    let ord = self.order.len() as u32;
                    self.order.push(cur_cid);
                    self.id_to_ord[cur_cid as usize] = ord;
                    cur_start += CHUNK_TARGET;
                    self.chunk_starts.push(cur_start);
                    let rem = total_len - cur_start;
                    cur_cid = self.alloc_chunk(CHUNK_TARGET.min(rem));
                }
                let off = self.chunks[cur_cid as usize].len() as u16;
                self.chunks[cur_cid as usize].push(d.row.id);
                self.insert_map_entry(d.row.id, d.leaving, cur_cid, off);
            }
        }
        if !self.chunks[cur_cid as usize].is_empty() {
            let ord = self.order.len() as u32;
            let len = self.chunks[cur_cid as usize].len();
            self.order.push(cur_cid);
            self.id_to_ord[cur_cid as usize] = ord;
            self.chunk_starts.push(cur_start + len);
        }
    }

    fn replace_equal_len(&mut self, old: &[DisplayRow], removed: &Range<usize>, replacement: &[DisplayRow]) {
        for d in &old[removed.clone()] {
            if self.pos_of(d.row.id).is_some_and(|p| removed.contains(&p)) {
                self.map.remove(&d.row.id);
            }
        }
        let mut ord = self.ord_for_display_ix(removed.start);
        let mut off = removed.start - self.chunk_starts[ord];
        for d in replacement {
            let cid = self.order[ord];
            let chunk_len = {
                let chunk = &mut self.chunks[cid as usize];
                chunk[off] = d.row.id;
                chunk.len()
            };
            self.insert_map_entry(d.row.id, d.leaving, cid, off as u16);
            off += 1;
            if off == chunk_len {
                ord += 1;
                off = 0;
            }
        }
    }

    fn apply_chunked_splice(&mut self, old: &[DisplayRow], removed: &Range<usize>, replacement: &[DisplayRow], new_len: usize) {
        if old.is_empty() || self.order.is_empty() {
            self.build_from_slices(&[replacement], new_len);
            return;
        }
        let (ord_lo, ord_hi) = if removed.start == old.len() {
            let last = self.order.len() - 1;
            (last, last)
        } else if removed.is_empty() {
            let ord = self.ord_for_display_ix(removed.start);
            (ord, ord)
        } else {
            (self.ord_for_display_ix(removed.start), self.ord_for_display_ix(removed.end - 1))
        };
        let span_start = self.chunk_starts[ord_lo];
        let span_end = self.chunk_starts[ord_hi + 1];
        let span_range = span_start..span_end;
        let prefix = &old[span_start..removed.start];
        let suffix = &old[removed.end..span_end];
        let combined_len = prefix.len() + replacement.len() + suffix.len();

        for d in &old[span_range.clone()] {
            if self.pos_of(d.row.id).is_some_and(|p| span_range.contains(&p)) {
                self.map.remove(&d.row.id);
            }
        }

        if ord_lo == ord_hi && combined_len > 0 && combined_len <= CHUNK_MAX {
            let cid = self.order[ord_lo];
            let mut chunk = std::mem::take(&mut self.chunks[cid as usize]);
            chunk.clear();
            chunk.reserve(combined_len);
            for d in prefix.iter().chain(replacement).chain(suffix) {
                let off = chunk.len() as u16;
                chunk.push(d.row.id);
                self.insert_map_entry(d.row.id, d.leaving, cid, off);
            }
            self.chunks[cid as usize] = chunk;
            let delta = replacement.len() as isize - removed.len() as isize;
            if delta != 0 {
                for s in &mut self.chunk_starts[ord_lo + 1..] {
                    *s = s.checked_add_signed(delta).expect("display_pos length overflow");
                }
            }
            return;
        }

        for &cid in &self.order[ord_lo..=ord_hi] {
            self.chunks[cid as usize].clear();
            self.free_chunks.push(cid);
        }

        let mut new_cids = Vec::new();
        let mut remaining = combined_len;
        let mut iter = prefix.iter().chain(replacement).chain(suffix);
        while remaining > 0 {
            let take = if remaining > CHUNK_TARGET && remaining < CHUNK_TARGET + CHUNK_TARGET / 2 {
                remaining
            } else {
                remaining.min(CHUNK_TARGET)
            };
            let cid = self.alloc_chunk(take);
            let mut chunk = std::mem::take(&mut self.chunks[cid as usize]);
            chunk.clear();
            chunk.reserve(take);
            for (off, d) in iter.by_ref().take(take).enumerate() {
                chunk.push(d.row.id);
                self.insert_map_entry(d.row.id, d.leaving, cid, off as u16);
            }
            self.chunks[cid as usize] = chunk;
            new_cids.push(cid);
            remaining -= take;
        }

        let old_span_chunks = ord_hi - ord_lo + 1;
        let new_span_chunks = new_cids.len();
        self.order.splice(ord_lo..=ord_hi, new_cids);
        if old_span_chunks == new_span_chunks {
            for ord in ord_lo..ord_lo + new_span_chunks {
                let cid = self.order[ord];
                self.id_to_ord[cid as usize] = ord as u32;
            }
        } else {
            for (rel, &cid) in self.order[ord_lo..].iter().enumerate() {
                self.id_to_ord[cid as usize] = (ord_lo + rel) as u32;
            }
        }
        self.chunk_starts.truncate(ord_lo + 1);
        let mut start = self.chunk_starts[ord_lo];
        for &cid in &self.order[ord_lo..] {
            start += self.chunks[cid as usize].len();
            self.chunk_starts.push(start);
        }
        debug_assert_eq!(self.chunk_starts.len(), self.order.len() + 1);
        debug_assert_eq!(self.chunk_starts.last().copied(), Some(new_len));
    }
}

/// Where each bullet sits in the page's display rows, kept in step with every splice. Pages past
/// [`LAZY_DISPLAY_POS_THRESHOLD`] rows index lazily, after a few misses.
#[derive(Default)]
pub struct DisplayPos {
    index: RefCell<PosIndex>,
    ready: Cell<bool>,
    unindexed_misses: Cell<u8>,
    hint_range: Range<usize>,
    last_scroll_top_row: Cell<usize>,
}

impl DisplayPos {
    pub fn is_ready(&self) -> bool {
        self.ready.get()
    }

    pub fn set_scroll_top_row(&self, row: usize) {
        self.last_scroll_top_row.set(row);
    }

    pub fn update_splice(&mut self, old: &[DisplayRow], removed: &Range<usize>, replacement: &[DisplayRow], new_len: usize) {
        let inserted_end = removed.start + replacement.len();
        self.hint_range = removed.start..inserted_end;
        self.last_scroll_top_row.set(self.last_scroll_top_row.get().min(new_len));
        if new_len == 0 {
            self.index.borrow_mut().clear_keep_capacity();
            self.ready.set(true);
            self.unindexed_misses.set(0);
            return;
        }
        if self.ready.get() && removed.len() == replacement.len() && removed.len() <= LAZY_DISPLAY_POS_THRESHOLD {
            if !removed.is_empty() {
                self.index.borrow_mut().replace_equal_len(old, removed, replacement);
            }
            return;
        }
        if self.ready.get() && removed.len().max(replacement.len()) <= LAZY_DISPLAY_POS_THRESHOLD {
            self.index.borrow_mut().apply_chunked_splice(old, removed, replacement, new_len);
            self.unindexed_misses.set(0);
            return;
        }
        if new_len <= LAZY_DISPLAY_POS_THRESHOLD {
            self.index.borrow_mut().build_from_slices(&[&old[..removed.start], replacement, &old[removed.end..]], new_len);
            self.ready.set(true);
            self.unindexed_misses.set(0);
            return;
        }
        self.index.borrow_mut().clear_keep_capacity();
        self.ready.set(false);
        self.unindexed_misses.set(0);
    }

    pub fn fast_window_lookup(&self, display: &[DisplayRow], id: NodeId) -> Option<usize> {
        if display.is_empty() {
            return None;
        }
        if self.ready.get() {
            let idx = self.index.borrow();
            let &(cid, off) = idx.map.get(&id)?;
            let ord = idx.id_to_ord[cid as usize] as usize;
            let d_ix = idx.chunk_starts[ord] + off as usize;
            return display.get(d_ix).filter(|d| !d.leaving && d.row.id == id).map(|_| d_ix);
        }
        if self.hint_range.len() <= MAX_FAST_HINT_SPAN {
            let h_lo = self.hint_range.start.saturating_sub(8).min(display.len());
            let h_hi = self.hint_range.end.saturating_add(8).min(display.len());
            if let Some(rel) = display[h_lo..h_hi].iter().position(|d| !d.leaving && d.row.id == id) {
                return Some(h_lo + rel);
            }
        }
        let scroll_top_row = self.last_scroll_top_row.get();
        let s_lo = scroll_top_row.saturating_sub(32).min(display.len());
        let s_hi = scroll_top_row.saturating_add(96).min(display.len());
        if let Some(rel) = display[s_lo..s_hi].iter().position(|d| !d.leaving && d.row.id == id) {
            return Some(s_lo + rel);
        }
        None
    }

    pub fn lookup(&self, display: &[DisplayRow], id: NodeId) -> Option<usize> {
        if display.is_empty() {
            return None;
        }
        if let Some(ix) = self.fast_window_lookup(display, id) {
            return Some(ix);
        }
        if self.ready.get() {
            return None;
        }
        let misses = self.unindexed_misses.get().saturating_add(1);
        self.unindexed_misses.set(misses);
        if misses <= 4 {
            return display.iter().position(|d| !d.leaving && d.row.id == id);
        }
        self.index.borrow_mut().build_from_slices(&[display], display.len());
        self.ready.set(true);
        self.unindexed_misses.set(0);
        self.fast_window_lookup(display, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_core::{Row, SearchRole};

    fn make_id(n: u128) -> NodeId {
        NodeId(n + 1)
    }

    fn row(id: NodeId, leaving: bool) -> DisplayRow {
        DisplayRow { row: Row { id, depth: 0, role: SearchRole::None }, leaving }
    }

    fn apply_and_verify(pos: &mut DisplayPos, display: &mut Vec<DisplayRow>, removed: Range<usize>, replacement: Vec<DisplayRow>) {
        let new_len = display.len() - removed.len() + replacement.len();
        pos.update_splice(display, &removed, &replacement, new_len);
        display.splice(removed, replacement);
        assert_eq!(display.len(), new_len);
    }

    fn verify_all_positions(pos: &DisplayPos, display: &[DisplayRow]) {
        assert!(pos.is_ready(), "DisplayPos must remain ready");
        let idx = pos.index.borrow();
        assert_eq!(idx.chunk_starts.len(), idx.order.len() + 1);
        assert_eq!(idx.chunk_starts[0], 0);
        assert_eq!(*idx.chunk_starts.last().unwrap(), display.len());
        for (ord, &cid) in idx.order.iter().enumerate() {
            assert_eq!(idx.id_to_ord[cid as usize] as usize, ord);
            assert!(!idx.chunks[cid as usize].is_empty(), "empty chunk left in order");
            assert_eq!(idx.chunk_starts[ord + 1] - idx.chunk_starts[ord], idx.chunks[cid as usize].len());
        }
        drop(idx);

        for (i, d) in display.iter().enumerate() {
            let expected = if d.leaving { display.iter().position(|x| !x.leaving && x.row.id == d.row.id) } else { Some(i) };
            assert_eq!(pos.lookup(display, d.row.id), expected, "mismatch at display index {i} for {:?}", d.row.id);
            assert_eq!(pos.fast_window_lookup(display, d.row.id), expected, "fast_window_lookup mismatch at {i}");
        }
    }

    #[test]
    fn incremental_splices_keep_10k_outline_indexed_and_exact() {
        let mut next_id = 1u128;
        let mut fresh_id = || {
            let id = make_id(next_id);
            next_id += 1;
            id
        };

        let n = 10_000usize;
        let initial: Vec<DisplayRow> = (0..n).map(|_| row(fresh_id(), false)).collect();
        let mut pos = DisplayPos::default();
        let mut display = Vec::new();
        apply_and_verify(&mut pos, &mut display, 0..0, initial);
        assert!(!pos.is_ready(), "> 4096 initial build should stay lazy");

        // Trigger index build after > 4 misses outside hint & scroll windows.
        pos.set_scroll_top_row(0);
        for k in 0..5 {
            let target_ix = 5_000 + k * 200;
            assert_eq!(pos.lookup(&display, display[target_ix].row.id), Some(target_ix));
        }
        assert!(pos.is_ready(), "5th miss must build chunked index");
        verify_all_positions(&pos, &display);

        // 1-row insert at head, middle, chunk boundary, and tail.
        for insert_at in [0usize, 256, 5_123, display.len()] {
            let inserted = row(fresh_id(), false);
            apply_and_verify(&mut pos, &mut display, insert_at..insert_at, vec![inserted]);
            assert!(pos.is_ready());
        }
        verify_all_positions(&pos, &display);

        // 1-row delete at head, chunk boundary, middle, and tail.
        let tail = display.len() - 1;
        for del_at in [tail, 5_123, 256, 0] {
            apply_and_verify(&mut pos, &mut display, del_at..del_at + 1, Vec::new());
            assert!(pos.is_ready());
        }
        verify_all_positions(&pos, &display);

        // Equal-length in-place replacement spanning multiple chunks.
        let eq_rep: Vec<DisplayRow> = (0..300).map(|_| row(fresh_id(), false)).collect();
        apply_and_verify(&mut pos, &mut display, 2_000..2_300, eq_rep);
        assert!(pos.is_ready());
        verify_all_positions(&pos, &display);

        // Uneven multi-row splices (expand and shrink across chunks).
        let grow_rep: Vec<DisplayRow> = (0..600).map(|_| row(fresh_id(), false)).collect();
        apply_and_verify(&mut pos, &mut display, 1_000..1_050, grow_rep);
        assert!(pos.is_ready());
        verify_all_positions(&pos, &display);

        let shrink_rep: Vec<DisplayRow> = (0..40).map(|_| row(fresh_id(), false)).collect();
        apply_and_verify(&mut pos, &mut display, 3_000..3_650, shrink_rep);
        assert!(pos.is_ready());
        verify_all_positions(&pos, &display);

        // Delete an entire chunk to force recycling, then insert again to reuse free_chunks.
        let (c_start, c_end) = {
            let idx = pos.index.borrow();
            (idx.chunk_starts[4], idx.chunk_starts[5])
        };
        apply_and_verify(&mut pos, &mut display, c_start..c_end, Vec::new());
        assert!(pos.is_ready());
        assert!(!pos.index.borrow().free_chunks.is_empty());
        let reuse_rep: Vec<DisplayRow> = (0..300).map(|_| row(fresh_id(), false)).collect();
        apply_and_verify(&mut pos, &mut display, c_start..c_start, reuse_rep);
        assert!(pos.is_ready());
        verify_all_positions(&pos, &display);

        // Repeated 1-row inserts at one position to cross CHUNK_MAX and trigger split.
        for _ in 0..(CHUNK_MAX + 10) {
            let inserted = row(fresh_id(), false);
            apply_and_verify(&mut pos, &mut display, 500..500, vec![inserted]);
            assert!(pos.is_ready());
        }
        verify_all_positions(&pos, &display);

        // Leaving row transitions + temporary coexistence preferring !leaving.
        let shared_id = display[4_000].row.id;
        let leaving_dup = row(shared_id, true);
        let leaving_only = row(fresh_id(), true);
        let live_id = fresh_id();
        apply_and_verify(&mut pos, &mut display, 1_200..1_200, vec![leaving_dup, leaving_only, row(live_id, false)]);
        assert!(pos.is_ready());
        // Coexisting leaving + live must resolve to the live row (shifted by +3).
        assert_eq!(pos.lookup(&display, shared_id), Some(4_003));
        assert_eq!(pos.lookup(&display, leaving_only.row.id), None);
        assert_eq!(pos.lookup(&display, live_id), Some(1_202));
        // Tick removes leaving rows cleanly and stays ready.
        apply_and_verify(&mut pos, &mut display, 1_200..1_202, Vec::new());
        assert!(pos.is_ready());
        verify_all_positions(&pos, &display);
    }

    #[test]
    fn bulk_splice_resets_and_rebuilds_cleanly() {
        let mut pos = DisplayPos::default();
        let mut display: Vec<DisplayRow> = (0..10_000).map(|i| row(make_id(i), false)).collect();
        pos.update_splice(&[], &(0..0), &display, display.len());
        assert!(!pos.is_ready());

        // Trigger index build.
        for k in 0..5 {
            assert_eq!(pos.lookup(&display, make_id(5_000 + k * 150)), Some((5_000 + k * 150) as usize));
        }
        assert!(pos.is_ready());

        // True bulk splice (> 4096 rows) drops ready back to false.
        let bulk: Vec<DisplayRow> = (20_000..25_000).map(|i| row(make_id(i), false)).collect();
        apply_and_verify(&mut pos, &mut display, 1_000..6_000, bulk);
        assert!(!pos.is_ready());

        // Absent id returns None without panicking; > 4 misses rebuilds.
        assert_eq!(pos.lookup(&display, make_id(999_999)), None);
        for k in 0..5 {
            let ix = 6_500 + k * 200;
            assert_eq!(pos.lookup(&display, display[ix].row.id), Some(ix));
        }
        assert!(pos.is_ready());

        // Subsequent 1-row edit keeps ready == true.
        apply_and_verify(&mut pos, &mut display, 42..42, vec![row(make_id(888_888), false)]);
        assert!(pos.is_ready());
        assert_eq!(pos.lookup(&display, make_id(888_888)), Some(42));
        assert_eq!(pos.lookup(&display, make_id(999_999)), None);

        // Shrinking to <= LAZY_DISPLAY_POS_THRESHOLD keeps ready == true.
        let rem = display.len() - 500;
        apply_and_verify(&mut pos, &mut display, 500..(500 + rem), Vec::new());
        assert!(pos.is_ready());
        verify_all_positions(&pos, &display);

        // Shrinking to 0 and re-populating works cleanly.
        let len = display.len();
        apply_and_verify(&mut pos, &mut display, 0..len, Vec::new());
        assert!(pos.is_ready());
        assert_eq!(pos.lookup(&display, make_id(0)), None);
        apply_and_verify(&mut pos, &mut display, 0..0, vec![row(make_id(777), false)]);
        assert!(pos.is_ready());
        assert_eq!(pos.lookup(&display, make_id(777)), Some(0));
    }
}
