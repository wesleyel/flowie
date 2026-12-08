//! Flattened display rows, list diffing/splicing, row animations, and reveal/follow.

use std::cell::{Cell, OnceCell, RefCell};
use std::ops::Range;

use flowie_core::search::{OutlineCursor, Query, SearchScratch};
use flowie_core::tree::{now_millis, Change, Edit as TreeEdit, Field, Tree};
use flowie_core::{merge_leaving, DisplayRow, NodeId, NodeIdMap, NodeIdSet, Row, SearchRole, ROOT};
use gpui::{px, App};

use crate::pages::{row_metrics_with, INDENT, PAD_X};
use crate::ui::anim::{self, Channel};
use crate::ui::theme::ActiveTheme;

use super::{NodePage, HEAD};

const MAX_ANIMATED_ROWS: usize = 150;
const BULK_ROWS: usize = 200;
const HINT_SAMPLE: usize = 64;
const LAZY_DISPLAY_POS_THRESHOLD: usize = 4096;
const CHUNK_TARGET: usize = 256;
const CHUNK_MAX: usize = 512;
const MAX_FAST_HINT_SPAN: usize = 64;
const MAX_INCREMENTAL_SEARCH_SUBTREE: usize = 2048;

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

#[derive(Default)]
pub(crate) struct DisplayPos {
    index: RefCell<PosIndex>,
    ready: Cell<bool>,
    unindexed_misses: Cell<u8>,
    hint_range: Range<usize>,
    last_scroll_top_row: Cell<usize>,
}

impl DisplayPos {
    pub(crate) fn is_ready(&self) -> bool {
        self.ready.get()
    }

    pub(crate) fn set_scroll_top_row(&self, row: usize) {
        self.last_scroll_top_row.set(row);
    }

    fn update_splice(&mut self, old: &[DisplayRow], removed: &Range<usize>, replacement: &[DisplayRow], new_len: usize) {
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

    pub(crate) fn fast_window_lookup(&self, display: &[DisplayRow], id: NodeId) -> Option<usize> {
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

    fn lookup(&self, display: &[DisplayRow], id: NodeId) -> Option<usize> {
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

fn sample_indices(len: usize, max_samples: usize) -> impl Iterator<Item = usize> {
    let step = len.div_ceil(max_samples.max(1)).max(1);
    (0..len).step_by(step)
}

/// The one splice between two sequences, excluding their matching prefix and suffix.
fn changed_ranges<T, U>(old: &[T], new: &[U], same: impl Fn(&T, &U) -> bool) -> (Range<usize>, Range<usize>) {
    let start = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let suffix = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    (start..old.len() - suffix, start..new.len() - suffix)
}

#[inline]
fn child_at_depth(tree: &Tree, row: Row, target_depth: usize) -> NodeId {
    let mut cur = row.id;
    for _ in target_depth..(row.depth as usize) {
        if cur == ROOT || cur.is_virtual() {
            return ROOT;
        }
        cur = tree.parent(cur);
    }
    cur
}

fn ancestor_chain_below(tree: &Tree, zoom: NodeId, id: NodeId) -> Option<Vec<NodeId>> {
    if id.is_virtual() || zoom.is_virtual() || !tree.contains(id) {
        return None;
    }
    let mut chain = Vec::new();
    let mut cur = id;
    while cur != zoom {
        if cur == ROOT || cur.is_virtual() {
            return None;
        }
        chain.push(cur);
        cur = tree.parent(cur);
    }
    chain.reverse();
    if chain[..chain.len().saturating_sub(1)].iter().any(|&a| tree.node(a).mirror != ROOT) {
        return None;
    }
    Some(chain)
}

pub(super) fn find_live_row_in_search(rows: &[Row], tree: &Tree, zoom: NodeId, id: NodeId) -> Option<usize> {
    if id.is_virtual() || zoom.is_virtual() {
        return None;
    }
    let chain = ancestor_chain_below(tree, zoom, id)?;
    let mut range = 0..rows.len();
    for (lvl, &curr) in chain.iter().enumerate() {
        let key = (tree.node(curr).rank.as_str(), curr);
        let pos = range.start
            + rows[range.clone()].partition_point(|&r| {
                let c = child_at_depth(tree, r, lvl);
                (tree.node(c).rank.as_str(), c) < key
            });
        if pos >= range.end || rows[pos].id != curr {
            return None;
        }
        if lvl + 1 == chain.len() {
            return Some(pos);
        }
        let end = pos + 1 + rows[pos + 1..range.end].partition_point(|&r| child_at_depth(tree, r, lvl) == curr);
        range = (pos + 1)..end;
    }
    None
}

fn build_row_index_map(rows: &[Row]) -> NodeIdMap<usize> {
    let mut map = NodeIdMap::with_capacity_and_hasher(rows.len(), Default::default());
    for (ix, r) in rows.iter().enumerate() {
        map.insert(r.id, ix);
    }
    map
}

#[allow(clippy::too_many_arguments)]
fn collect_filtered_subtree(
    tree: &Tree,
    root_id: NodeId,
    root_depth: u16,
    query: &Query,
    hide_completed: bool,
    search_expanded: &std::collections::HashSet<NodeId>,
    parent_expanded: bool,
    now: i64,
    sticky: &NodeIdSet,
    scratch: &mut SearchScratch,
) -> Vec<Row> {
    let hide = hide_completed && !query.wants_completed();
    let mut out = Vec::new();
    let root_node = tree.node(root_id);
    let root_content = tree.content(root_id);
    let root_sticky = sticky.contains(&root_id);
    if hide && root_content.completed && !root_sticky {
        return out;
    }
    let root_vis = !hide || !root_content.completed;
    let root_match = root_vis && query.matches_with(root_content, now, scratch);
    let root_via_exp = root_vis && parent_expanded;
    let root_role = if root_match {
        SearchRole::Match
    } else if root_via_exp {
        SearchRole::ExpandedDescendant
    } else if root_sticky {
        SearchRole::None
    } else {
        SearchRole::Ancestor
    };
    let mut path = vec![Row { id: root_id, depth: root_depth, role: root_role }];
    let mut exp_chain = vec![search_expanded.contains(&root_id) || search_expanded.contains(&tree.source(root_id))];
    let mut emitted = 0usize;
    if root_match || root_via_exp || root_sticky {
        out.push(path[0]);
        emitted = 1;
    }
    if root_node.mirror != ROOT || !tree.has_children(root_id) {
        return out;
    }
    let mut cursor = OutlineCursor::below(root_id);
    while let Some((desc_id, rel_d)) = cursor.next(tree) {
        let d_node = tree.node(desc_id);
        let d_content = tree.content(desc_id);
        let d_sticky = sticky.contains(&desc_id);
        if hide && d_content.completed && !d_sticky {
            cursor.skip_children();
            continue;
        }
        if d_node.mirror != ROOT {
            cursor.skip_children();
        }
        path.truncate(rel_d + 1);
        exp_chain.truncate(rel_d + 1);
        emitted = emitted.min(rel_d + 1);
        let p_exp = *exp_chain.last().unwrap_or(&false);
        let d_vis = !hide || !d_content.completed;
        let d_match = d_vis && query.matches_with(d_content, now, scratch);
        let d_via_exp = d_vis && p_exp;
        let row_depth = (root_depth as usize + 1 + rel_d).min(u16::MAX as usize) as u16;
        path.push(Row { id: desc_id, depth: row_depth, role: SearchRole::Ancestor });
        exp_chain.push(search_expanded.contains(&desc_id) || search_expanded.contains(&tree.source(desc_id)));
        if d_match || (d_via_exp && emitted == rel_d + 1) || d_sticky {
            path.last_mut().unwrap().role = if d_match {
                SearchRole::Match
            } else if d_via_exp {
                SearchRole::ExpandedDescendant
            } else {
                SearchRole::None
            };
            out.extend_from_slice(&path[emitted..]);
            emitted = path.len();
        }
    }
    out
}

impl NodePage {
    pub fn refresh(&mut self, animate: bool, cx: &mut App) {
        self.refresh_with(animate, false, cx);
    }

    pub fn refresh_reset(&mut self, cx: &mut App) {
        self.refresh_with(false, true, cx);
    }

    fn refresh_with(&mut self, animate: bool, mut reset_list: bool, cx: &mut App) {
        self.search_task = None;
        let zoom_missing = {
            let s = self.session.read(cx);
            self.zoom != ROOT && !s.ws.tree.contains(self.zoom)
        };
        if zoom_missing {
            self.zoom = ROOT;
            self.search_expanded.clear();
            self.search_sticky_nodes.clear();
            reset_list = true;
        }
        let opts = self.view_options(cx);
        self.highlight_terms = opts.query.as_ref().map(|q| q.highlight_terms()).unwrap_or_default();
        let sticky: std::sync::Arc<std::collections::HashSet<NodeId>> = if opts.query.is_some() && !self.search_sticky_nodes.is_empty() {
            std::sync::Arc::new(self.search_sticky_nodes.iter().copied().collect())
        } else {
            std::sync::Arc::default()
        };
        let new_rows = self.session.update(cx, |s, _| {
            let (rows, virtuals) = match &opts.query {
                Some(q) if !q.is_empty() => {
                    let mut scan = flowie_core::flatten::FilterRows::new(&s.ws.tree, self.zoom, q.clone(), opts.hide_completed)
                        .with_expansion(opts.search_expanded.clone(), opts.keep_visible)
                        .with_sticky(sticky);
                    scan.advance(&s.ws.tree, usize::MAX);
                    scan.finish()
                }
                _ => flowie_core::flatten_mapped(&s.ws.tree, self.zoom, &opts),
            };
            s.ws.tree.add_virtuals(virtuals);
            rows
        });

        self.apply_rows(new_rows, animate, reset_list, cx);
    }

    /// Update `self.rows` incrementally for local structural edits when a search filter is active,
    /// avoiding a synchronous full-outline rescan on the UI thread while keeping newly created or
    /// edited bullets visible.
    pub(super) fn try_incremental_search_refresh(&mut self, changes: &[Change], cx: &mut App) -> bool {
        let opts = self.view_options(cx);
        let Some(query) = opts.query else { return false };
        let hide_completed = opts.hide_completed;
        let hide = hide_completed && !query.wants_completed();
        let new_rows_opt = {
            let s = self.session.read(cx);
            let tree = &s.ws.tree;
            if self.zoom.is_virtual() || !tree.contains(self.zoom) || tree.node(self.zoom).mirror != ROOT {
                return false;
            }
            if changes.is_empty() || changes.iter().all(|c| matches!(c.edit, TreeEdit::Fold { .. })) {
                return true;
            }
            let mut affected: Vec<NodeId> = Vec::new();
            let mut created_in_tx: NodeIdSet = NodeIdSet::default();
            let mut sticky: NodeIdSet = self.search_sticky_nodes.clone();
            for c in changes {
                if c.id.is_virtual() {
                    return false;
                }
                match &c.edit {
                    TreeEdit::Fold { .. } => continue,
                    TreeEdit::Create { .. } => {
                        if tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                            return false;
                        }
                        created_in_tx.insert(c.id);
                        if tree.contains(c.id) && tree.is_ancestor(self.zoom, c.id) {
                            sticky.insert(c.id);
                        }
                        if !affected.contains(&c.id) {
                            affected.push(c.id);
                        }
                    }
                    TreeEdit::Remove(old_node) => {
                        if old_node.mirror != ROOT {
                            return false;
                        }
                        if !affected.contains(&c.id) {
                            affected.push(c.id);
                        }
                    }
                    TreeEdit::Set(patch) => {
                        if matches!(patch.after.field(), Field::Mirror) || tree.record(c.id).is_some_and(|n| n.mirror != ROOT) {
                            return false;
                        }
                        if matches!(patch.after.field(), Field::Text | Field::Note | Field::Position | Field::Kind)
                            && tree.contains(c.id)
                            && tree.is_ancestor(self.zoom, c.id)
                        {
                            sticky.insert(c.id);
                        }
                        if !affected.contains(&c.id) {
                            affected.push(c.id);
                        }
                    }
                }
            }

            let live_candidates: Vec<NodeId> =
                affected.iter().copied().filter(|&id| id != self.zoom && tree.contains(id) && tree.is_ancestor(self.zoom, id)).collect();
            let mut live_roots: Vec<(Vec<NodeId>, NodeId)> = Vec::new();
            for &id in &live_candidates {
                if live_candidates.iter().any(|&other| other != id && tree.is_ancestor(other, id)) {
                    continue;
                }
                let Some(chain) = ancestor_chain_below(tree, self.zoom, id) else { return false };
                live_roots.push((chain, id));
            }
            let mut total_nodes = 0usize;
            for &(_, root_id) in &live_roots {
                let mut stack = vec![root_id];
                while let Some(u) = stack.pop() {
                    total_nodes += 1;
                    if total_nodes > MAX_INCREMENTAL_SEARCH_SUBTREE {
                        return false;
                    }
                    if tree.node(u).mirror == ROOT {
                        stack.extend_from_slice(tree.children(u));
                    }
                }
            }

            // Phase 1: remove stale subtrees of modified/moved/deleted nodes from `new_rows`.
            let mut new_rows = self.rows.clone();
            let mut check_ancestors: Vec<(u16, NodeId)> = Vec::new();
            let mut phase1_map: Option<NodeIdMap<usize>> = None;
            let mut phase1_drained: usize = 0;
            for &id in &affected {
                if created_in_tx.contains(&id) {
                    continue;
                }
                let old_ix = self
                    .row_index(id)
                    .and_then(|ix| {
                        if new_rows.get(ix).is_some_and(|r| r.id == id) {
                            Some(ix)
                        } else {
                            ix.checked_sub(phase1_drained).filter(|&adj| new_rows.get(adj).is_some_and(|r| r.id == id))
                        }
                    })
                    .or_else(|| find_live_row_in_search(&new_rows, tree, self.zoom, id))
                    .or_else(|| {
                        if new_rows.len() <= 256 {
                            new_rows.iter().position(|r| r.id == id)
                        } else {
                            let map = phase1_map.get_or_insert_with(|| build_row_index_map(&new_rows));
                            map.get(&id).copied()
                        }
                    });
                let Some(ix) = old_ix else { continue };
                let d = new_rows[ix].depth;
                if d > 0 {
                    let mut want = d - 1;
                    for prev in new_rows[..ix].iter().rev() {
                        if prev.depth == want {
                            if !check_ancestors.iter().any(|&(_, aid)| aid == prev.id) {
                                check_ancestors.push((prev.depth, prev.id));
                            }
                            if want == 0 {
                                break;
                            }
                            want -= 1;
                        }
                    }
                }
                let end = ix + 1 + new_rows[ix + 1..].iter().take_while(|r| r.depth > d).count();
                phase1_drained += end - ix;
                new_rows.drain(ix..end);
                phase1_map = None;
            }

            // Phase 2: re-insert updated live subtrees in exact outline order.
            live_roots.sort_by(|(ca, _), (cb, _)| {
                for (&a, &b) in ca.iter().zip(cb.iter()) {
                    if a != b {
                        return (tree.node(a).rank.as_str(), a).cmp(&(tree.node(b).rank.as_str(), b));
                    }
                }
                ca.len().cmp(&cb.len())
            });
            let now = now_millis();
            let mut scratch = SearchScratch::default();
            for (chain, root_id) in live_roots {
                let k = chain.len() - 1;
                if hide && chain[..k].iter().any(|&anc| tree.content(anc).completed && !sticky.contains(&anc)) {
                    continue;
                }
                let parent_expanded = k > 0 && {
                    let pid = chain[k - 1];
                    self.search_expanded.contains(&pid) || self.search_expanded.contains(&tree.source(pid))
                };
                let sub_rows = collect_filtered_subtree(
                    tree,
                    root_id,
                    k as u16,
                    &query,
                    hide_completed,
                    &self.search_expanded,
                    parent_expanded,
                    now,
                    &sticky,
                    &mut scratch,
                );
                if sub_rows.is_empty() {
                    continue;
                }
                let mut parent_range = 0..new_rows.len();
                for (lvl, &curr) in chain.iter().enumerate() {
                    let curr_key = (tree.node(curr).rank.as_str(), curr);
                    let pos = parent_range.start
                        + new_rows[parent_range.clone()].partition_point(|&r| {
                            let c = child_at_depth(tree, r, lvl);
                            (tree.node(c).rank.as_str(), c) < curr_key
                        });
                    if lvl < k {
                        if pos < parent_range.end && new_rows[pos].id == curr {
                            let end =
                                pos + 1 + new_rows[pos + 1..parent_range.end].partition_point(|&r| child_at_depth(tree, r, lvl) == curr);
                            parent_range = (pos + 1)..end;
                        } else {
                            let mut bundle = Vec::with_capacity((k - lvl) + sub_rows.len());
                            for (d, &anc) in chain[lvl..k].iter().enumerate() {
                                bundle.push(Row { id: anc, depth: (lvl + d) as u16, role: SearchRole::Ancestor });
                            }
                            bundle.extend(sub_rows);
                            new_rows.splice(pos..pos, bundle);
                            break;
                        }
                    } else {
                        new_rows.splice(pos..pos, sub_rows);
                        break;
                    }
                }
            }

            // Phase 3: prune old ancestors that lost their last visible descendant and don't match on their own.
            check_ancestors.sort_by_key(|a| std::cmp::Reverse(a.0));
            let mut phase3_map: Option<NodeIdMap<usize>> = None;
            for (_, anc) in check_ancestors {
                if !tree.contains(anc) || !tree.is_ancestor(self.zoom, anc) {
                    let anc_ix = if new_rows.len() <= 256 {
                        new_rows.iter().position(|r| r.id == anc)
                    } else {
                        let map = phase3_map.get_or_insert_with(|| build_row_index_map(&new_rows));
                        map.get(&anc).copied()
                    };
                    if let Some(ix) = anc_ix {
                        new_rows.remove(ix);
                        phase3_map = None;
                    }
                    continue;
                }
                let Some(anc_ix) = find_live_row_in_search(&new_rows, tree, self.zoom, anc) else { continue };
                let d = new_rows[anc_ix].depth;
                let has_visible_child = new_rows.get(anc_ix + 1).is_some_and(|next| next.depth > d);
                if !has_visible_child {
                    let anc_content = tree.content(anc);
                    let self_matches =
                        sticky.contains(&anc) || ((!hide || !anc_content.completed) && query.matches_with(anc_content, now, &mut scratch));
                    if !self_matches {
                        new_rows.remove(anc_ix);
                        phase3_map = None;
                    }
                }
            }

            Some((query.highlight_terms(), new_rows))
        };

        let Some((highlights, new_rows)) = new_rows_opt else { return false };
        self.highlight_terms = highlights;
        self.apply_rows(new_rows, true, false, cx);
        true
    }

    pub(super) fn apply_rows(&mut self, new_rows: Vec<Row>, animate: bool, reset_list: bool, cx: &App) {
        // Unchanged rows on either side need no animation or hash table updates.
        let old_display = std::mem::take(&mut self.display);
        let (removed, inserted) = changed_ranges(&old_display, &new_rows, |a, b| !a.leaving && a.row == *b);
        let middle = &new_rows[inserted.clone()];
        let replacement = if animate && removed.len().max(inserted.len()) <= MAX_ANIMATED_ROWS {
            self.animate_splice(&old_display[removed.clone()], middle, cx)
        } else {
            middle.iter().map(|&row| DisplayRow { row, leaving: false }).collect()
        };
        self.rows = new_rows;
        self.rows_gen = self.rows_gen.wrapping_add(1);
        self.install_splice(old_display, removed, replacement, reset_list, cx);
        if let Some(b) = self.block {
            let tree = &self.session.read(cx).ws.tree;
            if self.resolve_row_index_in(b.anchor, tree).is_none() || self.resolve_row_index_in(b.head, tree).is_none() {
                self.block = None;
            }
        }
    }

    fn animate_splice(&mut self, old: &[DisplayRow], new: &[Row], cx: &App) -> Vec<DisplayRow> {
        let tree = &self.session.read(cx).ws.tree;
        let can_render = |id| tree.contains(id) || self.ghosts.contains_key(&tree.resolve(id));
        let previous: Vec<Row> =
            old.iter().filter(|d| (!d.leaving || !self.anims.is_leaving_done(d.row.id)) && can_render(d.row.id)).map(|d| d.row).collect();
        let old_ids: NodeIdSet = old.iter().filter(|d| !d.leaving).map(|d| d.row.id).collect();
        let merged = merge_leaving(&previous, new);
        for d in &merged {
            if d.leaving {
                if self.anims.t(d.row.id, Channel::Leave).is_none() {
                    self.anims.start(d.row.id, Channel::Leave, anim::ROW_OUT);
                }
            } else {
                self.anims.clear_leave(d.row.id);
                if !old_ids.contains(&d.row.id) {
                    self.anims.start(d.row.id, Channel::Enter, anim::ROW_IN);
                }
            }
        }
        merged
    }

    fn install_splice(
        &mut self,
        mut display: Vec<DisplayRow>,
        removed: Range<usize>,
        replacement: Vec<DisplayRow>,
        reset_list: bool,
        cx: &App,
    ) {
        let inserted = removed.start..removed.start + replacement.len();
        let new_len = display.len() - removed.len() + replacement.len();
        self.display_pos.update_splice(&display, &removed, &replacement, new_len);
        // A live row never shares its display ID with another row. Real mirrors have their own
        // ID and each projected child is keyed by its occurrence. Only track exceptional rows.
        // Drop leave tweens for rows a reset or a bulk edit removes before their animation ends.
        let has_leaving_in_replacement = replacement.iter().any(|d| d.leaving);
        for &ix in &self.leaving_indices {
            let id = display[ix].row.id;
            if !has_leaving_in_replacement || !replacement.iter().any(|d| d.leaving && d.row.id == id) {
                self.anims.clear_leave(id);
            }
        }
        if !self.virtual_rows.is_empty() {
            if removed.len() == display.len() {
                self.virtual_rows.clear();
            } else if !removed.is_empty() {
                let dropped: NodeIdSet = display[removed.clone()].iter().filter(|d| d.row.id.is_virtual()).map(|d| d.row.id).collect();
                if !dropped.is_empty() {
                    self.virtual_rows.retain(|id| !dropped.contains(id));
                }
            }
        }
        self.virtual_rows.extend(replacement.iter().filter(|d| !d.leaving && d.row.id.is_virtual()).map(|d| d.row.id));
        // changed_ranges only retains live rows in the prefix and suffix. tick can remove
        // several finished leave animations while retaining unfinished ones inside its splice.
        self.leaving_indices = if has_leaving_in_replacement {
            replacement.iter().zip(inserted.clone()).filter(|(d, _)| d.leaving).map(|(_, i)| i).collect()
        } else {
            Vec::new()
        };
        let changed = !removed.is_empty() || !inserted.is_empty();
        let anchor = if changed && !reset_list { self.splice_anchor(&display, &removed, &replacement, new_len) } else { None };
        let old_len = display.len();
        if removed == (0..old_len) {
            display = replacement;
        } else {
            display.splice(removed.clone(), replacement);
        }
        if reset_list || self.list.item_count() != old_len + HEAD + 1 || inserted.len() > BULK_ROWS {
            self.list.reset_with_uniform_height(new_len + HEAD + 1, self.row_height_hint(&display, cx));
        } else if changed {
            self.list.splice(removed.start + HEAD..removed.end + HEAD, inserted.len());
        }
        if let Some(anchor) = anchor {
            self.list.scroll_to(anchor);
        }
        if reset_list {
            self.heights.invalidate();
        } else {
            self.splice_height_estimates(&display, removed, inserted, cx);
        }
        self.display = display;
        self.display_gen = self.display_gen.wrapping_add(1);
        self.sync_scroll_top_row();
    }

    fn splice_anchor(
        &self,
        old: &[DisplayRow],
        removed: &Range<usize>,
        replacement: &[DisplayRow],
        new_len: usize,
    ) -> Option<gpui::ListOffset> {
        let scroll_top = self.list.logical_scroll_top();
        let top = scroll_top.item_ix.checked_sub(HEAD)?;
        let repl_map: OnceCell<NodeIdMap<usize>> = OnceCell::new();
        let new_pos = |old_ix: usize, id: NodeId| -> Option<usize> {
            if old_ix < removed.start {
                return Some(old_ix);
            }
            if old_ix >= removed.end {
                return Some(old_ix - removed.len() + replacement.len());
            }
            if replacement.len() <= 256 {
                replacement.iter().position(|d| d.row.id == id).map(|rel| removed.start + rel)
            } else {
                let map = repl_map.get_or_init(|| {
                    let mut m = NodeIdMap::with_capacity_and_hasher(replacement.len(), Default::default());
                    for (rel, d) in replacement.iter().enumerate() {
                        m.insert(d.row.id, removed.start + rel);
                    }
                    m
                });
                map.get(&id).copied()
            }
        };
        if let Some(ix) = old.get(top).and_then(|d| new_pos(top, d.row.id)) {
            return Some(gpui::ListOffset { item_ix: ix + HEAD, offset_in_item: scroll_top.offset_in_item });
        }
        if top == old.len() {
            return Some(gpui::ListOffset { item_ix: new_len + HEAD, offset_in_item: scroll_top.offset_in_item });
        }
        let mut depth = old.get(top)?.row.depth;
        let ancestor = old[..top].iter().enumerate().rev().find_map(|(old_ix, d)| {
            if d.row.depth >= depth {
                return None;
            }
            depth = d.row.depth;
            new_pos(old_ix, d.row.id)
        });
        let neighbor = || (top..old.len()).chain((0..top).rev()).find_map(|old_ix| new_pos(old_ix, old[old_ix].row.id));
        let item_ix = ancestor.or_else(neighbor).map_or(0, |ix| ix + HEAD);
        Some(gpui::ListOffset { item_ix, offset_in_item: px(0.) })
    }

    pub fn row_height_hint(&self, rows: &[DisplayRow], cx: &App) -> gpui::Pixels {
        let cfg = self.config.read(cx).config();
        let theme = cx.theme();
        let spacing = cfg.line_spacing;
        let base_row = spacing.line_h() + 6.0 + 2.0 * spacing.extra_row_pad();
        if rows.is_empty() {
            return px(base_row);
        }
        let has_cached = self.has_cached_heights();
        let s = self.session.read(cx);
        let tree = &s.ws.tree;
        let list_w = f32::from(self.list.viewport_bounds().size.width);
        let list_w = if list_w > 0. { list_w } else { 900. };
        let column = cfg.content_width.max_px().map_or(list_w, |max| list_w.min(max));
        let bottom_pad = 3.0 + spacing.extra_row_pad();
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);
        let (mut total, mut count) = (0.0f32, 0usize);
        for ix in sample_indices(rows.len(), HINT_SAMPLE) {
            let d = rows[ix];
            if d.leaving {
                continue;
            }
            if has_cached {
                if let Some(h) = self.heights.cached_height(d.row.id, d.row.depth) {
                    total += h;
                    count += 1;
                    continue;
                }
            }
            if !tree.contains(d.row.id) {
                continue;
            }
            let src = tree.content(d.row.id);
            let (font_size, line_h, top_pad) = row_metrics_with(src.kind, spacing, &theme.content);
            let text_w = column - 2. * PAD_X - d.row.depth as f32 * INDENT - 24.;
            let per_line = (text_w / (font_size * 0.5)).max(20.);
            let lines = (src.text.chars().count() as f32 / per_line).ceil().max(1.);
            let note = if src.note.is_empty() { 0.0 } else { note_line_h };
            let image = self.row_image(d.row.id, cx).map_or(0.0, |(_, info)| crate::image::image_box(info).1 + 6.0);
            total += line_h * lines + top_pad + bottom_pad + note + image;
            count += 1;
        }
        px(if count == 0 { base_row } else { total / count as f32 })
    }

    pub fn tick(&mut self, cx: &App) {
        if self.leaving_indices.iter().any(|&ix| self.anims.is_leaving_done(self.display[ix].row.id)) {
            let display = std::mem::take(&mut self.display);
            let range = self.leaving_indices[0]..self.leaving_indices.last().copied().unwrap() + 1;
            let tree = &self.session.read(cx).ws.tree;
            let new = display[range.clone()]
                .iter()
                .copied()
                .filter(|d| {
                    if !d.leaving || !self.anims.is_leaving_done(d.row.id) {
                        return true;
                    }
                    self.anims.clear_leave(d.row.id);
                    let real = tree.resolve(d.row.id);
                    if !tree.contains(real) {
                        self.ghosts.remove(&real);
                    }
                    false
                })
                .collect();
            self.install_splice(display, range, new, false, cx);
        }
        self.anims.gc();
        if !self.ghosts.is_empty() && self.leaving_indices.is_empty() {
            self.ghosts.clear();
        }
        if self.zoom_tween.is_some_and(|t| t.done()) {
            self.zoom_tween = None;
        }
        if self.search_tween.is_some_and(|(t, _)| t.done()) {
            self.search_tween = None;
        }
    }

    pub fn is_animating(&self) -> bool {
        self.anims.any_running()
            || self.zoom_tween.is_some()
            || self.search_tween.is_some()
            || !self.leaving_indices.is_empty()
            || self.wheel.running()
            || self.follow_edit > 0
    }

    pub fn row_index(&self, id: NodeId) -> Option<usize> {
        let ix = self.display_index(id)?;
        Some(ix - self.leaving_indices.partition_point(|&leaving| leaving < ix))
    }

    pub(super) fn sync_scroll_top_row(&self) {
        self.display_pos.set_scroll_top_row(self.list.logical_scroll_top().item_ix.saturating_sub(HEAD));
    }

    pub fn display_index(&self, id: NodeId) -> Option<usize> {
        self.sync_scroll_top_row();
        self.display_pos.lookup(&self.display, id)
    }

    pub(super) fn list_item(&self, id: NodeId) -> Option<usize> {
        if id == self.zoom && id != ROOT {
            return Some(0);
        }
        self.display_index(id).map(|ix| ix + HEAD)
    }

    pub fn row_on_screen(&self, id: NodeId) -> bool {
        let Some(ix) = self.list_item(id) else { return false };
        let view = self.list.viewport_bounds();
        self.list.bounds_for_item(ix).is_some_and(|b| b.top() < view.bottom() && b.bottom() > view.top())
    }

    pub(crate) fn reveal(&self, id: NodeId) {
        if let Some(ix) = self.list_item(id) {
            let before = self.list.logical_scroll_top();
            self.list.scroll_to_reveal_item(ix);
            if ix > before.item_ix {
                let after = self.list.logical_scroll_top();
                if after.item_ix < before.item_ix || (after.item_ix == before.item_ix && after.offset_in_item < before.offset_in_item) {
                    self.list.scroll_to(before);
                }
            }
        }
    }

    pub fn reveal_edit(&self) {
        let Some(id) = self.editing_node() else { return };
        if self.row_fully_on_screen(id) {
            return;
        }
        self.reveal(id);
    }

    pub fn follow_edit(&mut self) {
        if self.editing_node().is_none() {
            return;
        }
        self.heights.note_scroll();
        self.follow_edit = 8;
        self.reveal_edit();
    }

    pub fn follow_edit_frame(&mut self) {
        if self.follow_edit == 0 {
            return;
        }
        self.reveal_edit();
        let done =
            self.editing_node().is_none_or(|id| self.anims.t(id, Channel::Enter).is_none_or(|t| t >= 1.0) && self.row_fully_on_screen(id));
        if done {
            self.follow_edit = 0;
        } else {
            self.follow_edit -= 1;
        }
    }

    fn row_fully_on_screen(&self, id: NodeId) -> bool {
        let Some(ix) = self.list_item(id) else { return false };
        let view = self.list.viewport_bounds();
        self.list.bounds_for_item(ix).is_some_and(|b| {
            (b.top() >= view.top() && b.bottom() <= view.bottom()) || (b.top() <= view.top() && b.bottom() >= view.bottom())
        })
    }
}

#[cfg(test)]
mod chunked_pos_tests {
    use super::*;
    use flowie_core::{flatten_mapped, ViewOptions};

    fn make_id(n: u128) -> NodeId {
        NodeId(n + 1)
    }

    fn make_virtual_id(n: u128) -> NodeId {
        NodeId((n + 1) | (8u128 << 76))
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

    #[test]
    fn find_live_row_in_search_guards_folded_deleted_and_virtual() {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "parent");
        let folded_child = tree.create_at(parent, 0, "folded");
        tree.set_collapsed(parent, true);
        let mut visible = Vec::new();
        for i in 0..200 {
            visible.push(tree.create_at(ROOT, i + 1, &format!("item {i}")));
        }
        let deleted = tree.create_at(ROOT, 201, "gone");
        tree.remove(deleted);

        let (rows, _) = flatten_mapped(&tree, ROOT, &ViewOptions::default());
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, parent), Some(0));
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, visible[150]), Some(151));
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, folded_child), None);
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, deleted), None);
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, ROOT), None);
        assert_eq!(find_live_row_in_search(&rows, &tree, ROOT, make_virtual_id(1)), None);
        assert_eq!(find_live_row_in_search(&rows, &tree, make_virtual_id(1), parent), None);
    }
}
