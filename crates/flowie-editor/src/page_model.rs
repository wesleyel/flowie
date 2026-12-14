//! What an outline page shows, apart from how it draws it: the zoomed bullet, the search
//! filter, the flattened rows (plus the rows still animating out), and the block selection.
//!
//! The GPUI page owns one [`PageModel`] and keeps only view state of its own (the list's
//! scroll, measured heights, animations, popups). Everything here reads the tree it's given
//! and nothing else, so the rules can be tested and reused without a window.

use std::collections::HashSet;
use std::ops::Range;

use flowie_core::tree::Tree;
use flowie_core::{DisplayRow, Node, NodeId, NodeIdMap, NodeIdSet, Row, ROOT};

use crate::display_pos::DisplayPos;
use crate::row_find::find_live_row_in_search;
use crate::state::BlockSel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageDepthStep {
    More,
    Less,
}

#[derive(Default)]
pub struct PageModel {
    /// The bullet the page is zoomed into (`ROOT` for Home).
    pub zoom: NodeId,
    /// The search filter; empty when the page shows the outline as it is.
    pub query: String,
    /// Results the user unfolded to show their non-matching children.
    pub search_expanded: HashSet<NodeId>,
    /// Bullets created or edited while searching, kept in the results though they don't match.
    pub search_sticky_nodes: NodeIdSet,
    /// The query's terms, highlighted in the rows.
    pub highlight_terms: Vec<String>,
    /// The page's live rows, in outline order.
    pub rows: Vec<Row>,
    /// `rows` plus the rows animating out (`leaving`), in the order they're drawn.
    pub display: Vec<DisplayRow>,
    /// Sorted display indices of rows animating out. The other display rows correspond 1:1 to `rows`.
    pub leaving_indices: Vec<usize>,
    /// Projected rows inside mirrors may share a source with an edited row.
    pub virtual_rows: Vec<NodeId>,
    /// Where each displayed bullet is, by id.
    pub display_pos: DisplayPos,
    /// Bumped whenever `rows` is rebuilt, for caches derived from it.
    pub rows_gen: u64,
    /// True when `rows` was built while `tree.journal()` still held uncommitted entries,
    /// so the next commit's journal contains edits already reflected in `rows`.
    pub rows_had_uncommitted_journal: bool,
    /// Bumped whenever `display` is spliced, for display-range caches.
    pub display_gen: u64,
    /// Deleted bullets still drawn while their rows animate out.
    pub ghosts: NodeIdMap<Node>,
    /// The selected bullets, when the page selects whole bullets rather than text.
    pub block: Option<BlockSel>,
}

/// What [`PageModel::splice_display`] changed, for the view to follow.
pub struct DisplaySplice {
    /// The display rows that were replaced, by their old indices.
    pub removed: Range<usize>,
    /// Where the replacement rows are now.
    pub inserted: Range<usize>,
    /// The display length before the splice.
    pub old_len: usize,
    /// Rows that were animating out and are gone now, whose leave animations can stop.
    pub dropped_leaving: Vec<NodeId>,
}

impl DisplaySplice {
    pub fn changed(&self) -> bool {
        !self.removed.is_empty() || !self.inserted.is_empty()
    }
}

impl PageModel {
    pub fn new(zoom: NodeId) -> PageModel {
        PageModel { zoom, ..PageModel::default() }
    }

    /// A projected page has no local fold flags of its own. Search has a separate,
    /// transient expansion set. Do not write through either into the stored outline.
    pub fn can_step_depth(&self, tree: &Tree) -> bool {
        self.query.is_empty() && !self.zoom.is_virtual() && tree.get(self.zoom).is_some_and(|n| n.mirror == ROOT)
    }

    /// Walk the live page, not a possibly stale display snapshot. A step inward opens
    /// each visible folded branch just one level; a step outward closes only parents
    /// at the deepest open level, never reopening a shallower manually folded branch.
    pub fn step_depth(&self, tree: &mut Tree, step: PageDepthStep, hide_completed: bool) -> bool {
        if !self.can_step_depth(tree) {
            return false;
        }
        let visible = |id| !hide_completed || !tree.content(id).completed;
        let has_children = |id| tree.children(tree.source(id)).iter().copied().any(visible);
        let mut open = Vec::new();
        let mut close = Vec::new();
        let mut deepest = 0;
        let mut stack = vec![(self.zoom, 0usize)];
        while let Some((parent, depth)) = stack.pop() {
            for &id in tree.children(parent) {
                if !visible(id) || !has_children(id) {
                    continue;
                }
                // A mirror owns its fold, but all projected descendants share source
                // records. Reveal the existing projection as a unit without editing it.
                let local = tree.node(id).mirror == ROOT;
                if tree.node(id).collapsed {
                    if step == PageDepthStep::More {
                        open.push(id);
                        if local {
                            // Opening a manually folded branch can otherwise expose
                            // arbitrarily many old open levels in a single step.
                            close.extend(
                                tree.children(id).iter().copied().filter(|&c| visible(c) && !tree.node(c).collapsed && has_children(c)),
                            );
                        }
                    }
                    continue;
                }
                if step == PageDepthStep::Less && depth >= deepest {
                    if depth > deepest {
                        close.clear();
                        deepest = depth;
                    }
                    close.push(id);
                }
                if local {
                    stack.push((id, depth + 1));
                }
            }
        }
        // Some ostensibly hidden children are already open in a mirror. Their
        // flags are shared: never hide an existing projection on a "more" step.
        if step == PageDepthStep::More && !close.is_empty() && !self.virtual_rows.is_empty() {
            let projected: NodeIdSet = self.virtual_rows.iter().map(|&id| tree.resolve(id)).collect();
            close.retain(|id| !projected.contains(id));
        }
        let changed = !open.is_empty() || !close.is_empty();
        for id in close {
            tree.set_collapsed(id, true);
        }
        for id in open {
            tree.set_collapsed(id, false);
        }
        changed
    }

    /// At most one locally owned level disappears per step. Find its parent by
    /// occurrence, not by following a projected row back to its source page.
    pub fn folded_parent(&self, id: NodeId, tree: &Tree) -> Option<NodeId> {
        let ix = self.row_index(id)?;
        let mut depth = self.rows[ix].depth;
        let mut folded = None;
        for row in self.rows[..ix].iter().rev() {
            if row.depth >= depth {
                continue;
            }
            // A source on this page may fold the projected parent too. Walk
            // through the virtual path until we reach its owning mirror.
            if tree.get(row.id).is_some_and(|n| n.collapsed) {
                folded = Some(row.id);
            }
            if !row.id.is_virtual() {
                break;
            }
            depth = row.depth;
        }
        folded
    }

    /// The live row index of bullet `id`.
    pub fn row_index(&self, id: NodeId) -> Option<usize> {
        let ix = self.display_index(id)?;
        Some(ix - self.leaving_indices.partition_point(|&leaving| leaving < ix))
    }

    /// The display index of bullet `id`.
    pub fn display_index(&self, id: NodeId) -> Option<usize> {
        self.display_pos.lookup(&self.display, id)
    }

    /// The display index of live row `row_ix`, counting the leaving rows before it.
    pub fn row_to_display_index(&self, row_ix: usize) -> usize {
        if self.leaving_indices.is_empty() {
            return row_ix;
        }
        let mut d = row_ix;
        for &leaving in &self.leaving_indices {
            if leaving <= d {
                d += 1;
            } else {
                break;
            }
        }
        d
    }

    /// Whether the rows are the zoomed subtree in exact outline order, so a bullet can be
    /// found by its ancestors' ranks rather than by building the id index.
    fn exact_tree_order(&self, id: NodeId, tree: &Tree) -> bool {
        self.query.is_empty()
            && self.virtual_rows.is_empty()
            && !self.zoom.is_virtual()
            && !id.is_virtual()
            && tree.get(self.zoom).is_none_or(|n| n.mirror == ROOT)
    }

    /// [`Self::display_index`] without building the id index of a large page when the rows
    /// are in tree order.
    pub fn resolve_display_index_in(&self, id: NodeId, tree: &Tree) -> Option<usize> {
        if let Some(d_ix) = self.display_pos.fast_window_lookup(&self.display, id) {
            return Some(d_ix);
        }
        if self.display_pos.is_ready() {
            return None;
        }
        if self.exact_tree_order(id, tree) {
            return find_live_row_in_search(&self.rows, tree, self.zoom, id).map(|r_ix| self.row_to_display_index(r_ix));
        }
        self.display_index(id)
    }

    /// [`Self::row_index`] without building the id index of a large page when the rows are
    /// in tree order.
    pub fn resolve_row_index_in(&self, id: NodeId, tree: &Tree) -> Option<usize> {
        if let Some(d_ix) = self.display_pos.fast_window_lookup(&self.display, id) {
            return Some(d_ix - self.leaving_indices.partition_point(|&leaving| leaving < d_ix));
        }
        if self.display_pos.is_ready() {
            return None;
        }
        if self.exact_tree_order(id, tree) {
            return find_live_row_in_search(&self.rows, tree, self.zoom, id);
        }
        self.row_index(id)
    }

    /// Drops the block selection when one of its ends is no longer on the page.
    pub fn drop_stale_block(&mut self, tree: &Tree) {
        if let Some(b) = self.block {
            if self.resolve_row_index_in(b.anchor, tree).is_none() || self.resolve_row_index_in(b.head, tree).is_none() {
                self.block = None;
            }
        }
    }

    /// Replaces `display[removed]` with `replacement` (taken out of `self.display` by the
    /// caller, which may have read the old rows meanwhile) and keeps the leaving rows, the
    /// virtual rows and the position index in step.
    pub fn splice_display(&mut self, mut display: Vec<DisplayRow>, removed: Range<usize>, replacement: Vec<DisplayRow>) -> DisplaySplice {
        let inserted = removed.start..removed.start + replacement.len();
        let old_len = display.len();
        let new_len = old_len - removed.len() + replacement.len();
        self.display_pos.update_splice(&display, &removed, &replacement, new_len);
        // A live row never shares its display ID with another row. Real mirrors have their own
        // ID and each projected child is keyed by its occurrence. Only track exceptional rows.
        let has_leaving_in_replacement = replacement.iter().any(|d| d.leaving);
        let delta = replacement.len() as isize - removed.len() as isize;
        let mut next_leaving =
            Vec::with_capacity(self.leaving_indices.len() + if has_leaving_in_replacement { replacement.len() } else { 0 });
        let mut dropped_leaving = Vec::new();
        let mut repl_inserted = false;
        let push_repl = |out: &mut Vec<usize>| {
            if has_leaving_in_replacement {
                for (d, i) in replacement.iter().zip(inserted.clone()) {
                    if d.leaving {
                        out.push(i);
                    }
                }
            }
        };
        for &ix in &self.leaving_indices {
            if ix < removed.start {
                next_leaving.push(ix);
            } else if ix < removed.end {
                let id = display[ix].row.id;
                if !has_leaving_in_replacement || !replacement.iter().any(|d| d.leaving && d.row.id == id) {
                    dropped_leaving.push(id);
                }
            } else {
                if !repl_inserted {
                    push_repl(&mut next_leaving);
                    repl_inserted = true;
                }
                next_leaving.push(ix.checked_add_signed(delta).expect("leaving index underflow"));
            }
        }
        if !repl_inserted {
            push_repl(&mut next_leaving);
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
        self.leaving_indices = next_leaving;
        let splice = DisplaySplice { removed, inserted, old_len, dropped_leaving };
        if splice.removed == (0..old_len) {
            display = replacement;
        } else if splice.changed() {
            display.splice(splice.removed.clone(), replacement);
        }
        self.display = display;
        self.display_gen = self.display_gen.wrapping_add(1);
        splice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: u128, leaving: bool) -> DisplayRow {
        DisplayRow { row: Row { id: NodeId(n + 1), depth: 0, role: Default::default() }, leaving }
    }

    #[test]
    fn splice_display_keeps_leaving_rows_indexed() {
        let mut m = PageModel::new(ROOT);
        let display = (0..6).map(|i| row(i, false)).collect();
        m.splice_display(display, 0..0, Vec::new());
        // Rows 1 and 2 start leaving; the rest stay put.
        let display = std::mem::take(&mut m.display);
        let s = m.splice_display(display, 1..3, vec![row(1, true), row(2, true)]);
        assert_eq!(s.inserted, 1..3);
        assert_eq!(m.leaving_indices, vec![1, 2]);
        assert_eq!(m.row_index(NodeId(4)), Some(1));
        assert_eq!(m.row_to_display_index(1), 3);
        // A new row lands before them: they shift down by one.
        let display = std::mem::take(&mut m.display);
        let s = m.splice_display(display, 0..0, vec![row(10, false)]);
        assert!(s.dropped_leaving.is_empty());
        assert_eq!(m.leaving_indices, vec![2, 3]);
        // Removing the leaving rows reports them.
        let display = std::mem::take(&mut m.display);
        let s = m.splice_display(display, 2..4, Vec::new());
        assert_eq!(s.dropped_leaving, vec![NodeId(2), NodeId(3)]);
        assert!(m.leaving_indices.is_empty());
        assert_eq!(m.display.len(), 5);
    }
}
