//! Row-to-row motion and multi-row block selection.

use std::ops::RangeInclusive;

use flowie_core::{BlockKind, NodeId, NodeIdSet, Tree, ROOT};
use gpui::{App, Context, Window};

use flowie_ui::text::rich::EditMap;

use super::{BlockSel, NodePage, Target};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BlockRangeKey {
    rows_gen: u64,
    display_gen: u64,
    block: BlockSel,
}

#[derive(Default)]
pub(crate) struct BlockRangeCache {
    memo: Option<(BlockRangeKey, Option<RangeInclusive<usize>>, Option<RangeInclusive<usize>>)>,
    anchor_memo: Option<(u64, NodeId, Option<usize>)>,
    head_memo: Option<(u64, NodeId, Option<usize>)>,
}

/// Everything `NodePage::targets` depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TargetsKey {
    revision: u64,
    rows_gen: u64,
    zoom: NodeId,
    block: Option<BlockSel>,
    editing: Option<NodeId>,
}

/// `NodePage::targets` for one [`TargetsKey`], plus a summary computed on first use.
pub(crate) struct TargetsMemo {
    key: TargetsKey,
    ids: std::sync::Arc<[NodeId]>,
    summary: std::cell::OnceCell<TargetSummary>,
}

/// What every target has in common, for the color and block-type menu checkmarks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TargetSummary {
    /// `Some(c)`: every target's text is colored `c` throughout (`None` inside = no color).
    pub color: Option<Option<u8>>,
    /// `Some(k)`: every target is a `k` block.
    pub kind: Option<BlockKind>,
    /// Whether there is at least one target bullet.
    pub has_targets: bool,
    /// Whether at least one live target bullet is not a `BlockKind::Code` block.
    pub has_non_code: bool,
}

impl TargetSummary {
    fn of(ids: &[NodeId], tree: &Tree) -> Self {
        let mut color: Option<Option<Option<u8>>> = None;
        let mut kind: Option<Option<BlockKind>> = None;
        let mut has_non_code = false;
        for &id in ids {
            let this_kind = tree.contains(id).then(|| tree.kind(id));
            if this_kind.is_some_and(|k| k != BlockKind::Code) {
                has_non_code = true;
            }
            let this_color = tree.get(tree.source(id)).and_then(|n| {
                let cs = flowie_core::markup::colors_in(&n.text, 0..n.text.len());
                let first = *cs.first()?;
                cs.iter().all(|c| *c == first).then_some(first)
            });
            kind = Some(match kind {
                None => this_kind,
                Some(k) => k.filter(|k| Some(*k) == this_kind),
            });
            color = Some(match color {
                None => this_color,
                Some(c) => c.filter(|c| Some(*c) == this_color),
            });
        }
        Self { color: color.flatten(), kind: kind.flatten(), has_targets: !ids.is_empty(), has_non_code }
    }
}

impl NodePage {
    pub(super) fn neighbor(&self, id: NodeId, delta: isize) -> Option<NodeId> {
        let ix = self.row_index(id)? as isize + delta;
        (ix >= 0).then(|| self.rows.get(ix as usize).map(|r| r.id)).flatten()
    }

    pub(super) fn char_col(&self, cx: &App) -> usize {
        let Some(e) = &self.edit else { return 0 };
        let text = self.edit_text(cx);
        self.edit_map(cx).column(&text, e.caret())
    }

    fn offset_for_col(&self, row: NodeId, col: usize, cx: &App) -> usize {
        let s = self.session.read(cx);
        let content = s.ws.tree.content(row);
        let text = &content.text;
        let code = content.kind == BlockKind::Code;
        EditMap::folded(text, code).offset_for_column(text, col)
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let len = self.edit_text(cx).len();
        if let Some(e) = self.edit.as_mut() {
            if e.sel == (0..len) && matches!(e.target, Target::Text(_)) {
                if let (Some(first), Some(last)) = (self.rows.first(), self.rows.last()) {
                    self.set_block_only(Some(BlockSel { anchor: first.id, head: last.id }), cx);
                }
            } else {
                e.sel = 0..len;
                e.reversed = false;
            }
            cx.notify();
        } else if let (Some(first), Some(last)) = (self.rows.first(), self.rows.last()) {
            self.set_block_only(Some(BlockSel { anchor: first.id, head: last.id }), cx);
            cx.notify();
        }
    }

    pub fn up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_move(-1, cx) {
            return;
        }
        if let Some(b) = self.block {
            if let Some(prev) = self.neighbor(b.head, -1) {
                self.block = Some(BlockSel { anchor: prev, head: prev });
                self.reveal(prev);
                cx.notify();
            }
            return;
        }
        if self.vertical(-1, false, cx) {
            return;
        }
        let col = self.char_col(cx);
        match self.edit_target() {
            Some(Target::Text(id)) => {
                let prev = self
                    .neighbor(id, -1)
                    .or_else(|| (self.zoom != ROOT && self.rows.first().map(|r| r.id) == Some(id)).then_some(self.zoom));
                if let Some(prev) = prev {
                    let off = self.offset_for_col(prev, col, cx);
                    self.start_edit(Target::Text(prev), off, window, cx);
                }
            }
            Some(Target::Note(id)) => self.start_edit(Target::Text(id), 0, window, cx),
            None => self.enter_from_idle(window, cx),
        }
    }

    pub fn down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_move(1, cx) {
            return;
        }
        if let Some(b) = self.block {
            if let Some(next) = self.neighbor(b.head, 1) {
                self.block = Some(BlockSel { anchor: next, head: next });
                self.reveal(next);
                cx.notify();
            }
            return;
        }
        if self.vertical(1, false, cx) {
            return;
        }
        let col = self.char_col(cx);
        match self.edit_target() {
            Some(Target::Text(id)) => {
                let next = if id == self.zoom { self.rows.first().map(|r| r.id) } else { self.neighbor(id, 1) };
                if let Some(next) = next {
                    let off = self.offset_for_col(next, col, cx);
                    self.start_edit(Target::Text(next), off, window, cx);
                }
            }
            Some(Target::Note(id)) => {
                let next = if id == self.zoom { self.rows.first().map(|r| r.id) } else { self.neighbor(id, 1) };
                if let Some(next) = next {
                    self.start_edit(Target::Text(next), 0, window, cx);
                }
            }
            None => self.enter_from_idle(window, cx),
        }
    }

    pub fn select_up(&mut self, cx: &mut Context<Self>) {
        self.extend_block(-1, cx);
    }

    pub fn select_down(&mut self, cx: &mut Context<Self>) {
        self.extend_block(1, cx);
    }

    pub fn page_move(&mut self, dir: isize, select: bool, cx: &mut Context<Self>) {
        if !select && self.inline_page(dir, cx) {
            return;
        }
        if let Some(b) = self.block {
            let Some(target) = self.page_target_row(b.head, dir) else { return };
            let anchor = if select { b.anchor } else { target };
            self.block = Some(BlockSel { anchor, head: target });
            self.scroll_page_to_row(dir, target);
            cx.notify();
            return;
        }
        let step = self.outline_page_step();
        if self.page_in_editor(dir, select, step, cx) {
            if dir != 0 && step > 0. {
                self.scroll_outline_page(dir);
            }
            return;
        }
        let Some(target) = self.edit.as_ref().map(|e| e.target) else {
            if select {
                if let Some(anchor) = self.top_visible_row() {
                    let head = self.page_target_row(anchor, dir).unwrap_or(anchor);
                    self.block = Some(BlockSel { anchor, head });
                    self.scroll_page_to_row(dir, head);
                    cx.notify();
                    return;
                }
            }
            self.scroll_outline_page(dir);
            cx.notify();
            return;
        };
        match target {
            Target::Note(id) => {
                if id == self.zoom {
                    if select || dir < 0 {
                        let to = if dir < 0 { 0 } else { self.edit_text(cx).len() };
                        self.move_caret(to, select, cx);
                        return;
                    }
                    let Some(first) = self.rows.first().map(|r| r.id) else { return };
                    let target = self.page_target_row(first, dir).unwrap_or(first);
                    self.scroll_page_to_row(dir, target);
                    self.begin_edit(Target::Text(target), 0, false, cx);
                    return;
                }
                if select {
                    let to = if dir < 0 { 0 } else { self.edit_text(cx).len() };
                    self.move_caret(to, true, cx);
                    return;
                }
                let Some(target) = self.page_target_row(id, dir) else { return };
                self.scroll_page_to_row(dir, target);
                self.begin_edit(Target::Text(target), 0, false, cx);
            }
            Target::Text(id) => {
                if id == self.zoom {
                    if select || dir < 0 {
                        let to = if dir < 0 { 0 } else { self.edit_text(cx).len() };
                        self.move_caret(to, select, cx);
                        return;
                    }
                    let Some(first) = self.rows.first().map(|r| r.id) else { return };
                    let target = self.page_target_row(first, dir).unwrap_or(first);
                    let off = self.offset_for_col(target, self.char_col(cx), cx);
                    self.scroll_page_to_row(dir, target);
                    self.begin_edit(Target::Text(target), off, false, cx);
                    return;
                }
                let target_row = self.page_target_row(id, dir);
                if target_row.is_none() || target_row == Some(id) {
                    if !select && dir < 0 && self.zoom != ROOT {
                        let off = self.offset_for_col(self.zoom, self.char_col(cx), cx);
                        self.scroll_page_to_row(dir, self.zoom);
                        self.begin_edit(Target::Text(self.zoom), off, false, cx);
                    } else {
                        let to = if dir < 0 { 0 } else { self.edit_text(cx).len() };
                        self.move_caret(to, select, cx);
                    }
                    return;
                }
                let target_row = target_row.unwrap();
                if select {
                    self.set_block_only(Some(BlockSel { anchor: id, head: target_row }), cx);
                    self.scroll_page_to_row(dir, target_row);
                    cx.notify();
                } else {
                    let off = self.offset_for_col(target_row, self.char_col(cx), cx);
                    self.scroll_page_to_row(dir, target_row);
                    self.begin_edit(Target::Text(target_row), off, false, cx);
                }
            }
        }
    }

    pub(super) fn select_block_edge(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        let Some(target) = (if forward { self.rows.last() } else { self.rows.first() }).map(|r| r.id) else {
            return;
        };
        let anchor = if extend { self.block.map(|b| b.anchor).or_else(|| self.top_visible_row()).unwrap_or(target) } else { target };
        self.set_block_only(Some(BlockSel { anchor, head: target }), cx);
        self.reveal(target);
        cx.notify();
    }

    fn extend_block(&mut self, dir: isize, cx: &mut Context<Self>) {
        if let Some(b) = self.block {
            if let Some(n) = self.neighbor(b.head, dir) {
                self.block = Some(BlockSel { anchor: b.anchor, head: n });
                self.reveal(n);
                cx.notify();
            }
            return;
        }
        if self.vertical(dir, true, cx) {
            return;
        }
        let Some(e) = self.edit.as_ref() else { return };
        let target = e.target;
        let len = self.edit_text(cx).len();
        let at_edge = if dir < 0 { e.sel.start == 0 && e.sel.end == e.caret() && e.caret() == 0 } else { e.caret() == len };
        if !at_edge && (dir >= 0 || e.caret() != 0) {
            let to = if dir < 0 { 0 } else { len };
            self.move_caret(to, true, cx);
            return;
        }
        let Target::Text(id) = target else { return };
        if id == self.zoom {
            return;
        }
        let head = self.neighbor(id, dir).unwrap_or(id);
        self.set_block_only(Some(BlockSel { anchor: id, head }), cx);
        cx.notify();
    }

    pub(super) fn resolve_display_index_in(&self, id: NodeId, tree: &Tree) -> Option<usize> {
        if let Some(d_ix) = self.display_pos.fast_window_lookup(&self.display, id) {
            return Some(d_ix);
        }
        if self.display_pos.is_ready() {
            return None;
        }
        let exact_tree_order = self.query.is_empty()
            && self.virtual_rows.is_empty()
            && !self.zoom.is_virtual()
            && !id.is_virtual()
            && tree.get(self.zoom).is_none_or(|n| n.mirror == ROOT);
        if exact_tree_order {
            return flowie_editor::row_find::find_live_row_in_search(&self.rows, tree, self.zoom, id)
                .map(|r_ix| self.row_to_display_index(r_ix));
        }
        self.display_index(id)
    }

    pub(super) fn list_item_in(&self, id: NodeId, tree: &Tree) -> Option<usize> {
        if id == self.zoom && id != ROOT {
            return Some(0);
        }
        self.resolve_display_index_in(id, tree).map(|ix| ix + super::HEAD)
    }

    pub(super) fn resolve_row_index_in(&self, id: NodeId, tree: &Tree) -> Option<usize> {
        if let Some(d_ix) = self.display_pos.fast_window_lookup(&self.display, id) {
            return Some(d_ix - self.leaving_indices.partition_point(|&leaving| leaving < d_ix));
        }
        if self.display_pos.is_ready() {
            return None;
        }
        let exact_tree_order = self.query.is_empty()
            && self.virtual_rows.is_empty()
            && !self.zoom.is_virtual()
            && !id.is_virtual()
            && tree.get(self.zoom).is_none_or(|n| n.mirror == ROOT);
        if exact_tree_order {
            return flowie_editor::row_find::find_live_row_in_search(&self.rows, tree, self.zoom, id);
        }
        self.row_index(id)
    }

    pub(super) fn row_to_display_index(&self, row_ix: usize) -> usize {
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

    fn resolve_block_ranges_in(&self, tree: &Tree) -> (Option<RangeInclusive<usize>>, Option<RangeInclusive<usize>>) {
        let Some(b) = self.block else {
            return (None, None);
        };
        let key = BlockRangeKey { rows_gen: self.rows_gen, display_gen: self.display_gen, block: b };
        if let Some((k, row_r, disp_r)) = &self.block_range_cache.borrow().memo {
            if *k == key {
                return (row_r.clone(), disp_r.clone());
            }
        }
        let anchor_row = {
            let cached = self
                .block_range_cache
                .borrow()
                .anchor_memo
                .and_then(|(rg, aid, ix)| (rg == self.rows_gen && aid == b.anchor).then_some(ix));
            match cached {
                Some(ix) => ix,
                None => {
                    let ix = self.resolve_row_index_in(b.anchor, tree);
                    self.block_range_cache.borrow_mut().anchor_memo = Some((self.rows_gen, b.anchor, ix));
                    ix
                }
            }
        };
        let head_row = if b.head == b.anchor {
            anchor_row
        } else {
            let cached =
                self.block_range_cache.borrow().head_memo.and_then(|(rg, hid, ix)| (rg == self.rows_gen && hid == b.head).then_some(ix));
            match cached {
                Some(ix) => ix,
                None => {
                    let ix = self.resolve_row_index_in(b.head, tree);
                    self.block_range_cache.borrow_mut().head_memo = Some((self.rows_gen, b.head, ix));
                    ix
                }
            }
        };
        let (row_range, display_range) = match (anchor_row, head_row) {
            (Some(a), Some(h)) => {
                let (lo, hi) = (a.min(h), a.max(h));
                let (d_lo, d_hi) = (self.row_to_display_index(lo), self.row_to_display_index(hi));
                (Some(lo..=hi), Some(d_lo..=d_hi))
            }
            _ => (None, None),
        };
        self.block_range_cache.borrow_mut().memo = Some((key, row_range.clone(), display_range.clone()));
        (row_range, display_range)
    }

    pub(super) fn warm_block_selection(&self, cx: &App) {
        if self.block.is_some() {
            let tree = &self.session.read(cx).ws.tree;
            let _ = self.resolve_block_ranges_in(tree);
        }
    }

    pub(super) fn is_display_row_block_selected(&self, display_ix: usize, cx: &App) -> bool {
        if self.block.is_none() {
            return false;
        }
        let tree = &self.session.read(cx).ws.tree;
        self.resolve_block_ranges_in(tree).1.is_some_and(|r| r.contains(&display_ix))
    }

    pub fn is_block_selected(&self, id: NodeId) -> bool {
        let Some(b) = self.block else { return false };
        let key = BlockRangeKey { rows_gen: self.rows_gen, display_gen: self.display_gen, block: b };
        if let Some((k, Some(row_r), _)) = &self.block_range_cache.borrow().memo {
            if *k == key {
                return self.row_index(id).is_some_and(|i| row_r.contains(&i));
            }
        }
        let (Some(a), Some(h), Some(i)) = (self.row_index(b.anchor), self.row_index(b.head), self.row_index(id)) else {
            return false;
        };
        a.min(h) <= i && i <= a.max(h)
    }

    pub fn block_ids(&self) -> Vec<NodeId> {
        let Some(b) = self.block else { return Vec::new() };
        let key = BlockRangeKey { rows_gen: self.rows_gen, display_gen: self.display_gen, block: b };
        if let Some((k, Some(row_r), _)) = &self.block_range_cache.borrow().memo {
            if *k == key {
                return self.rows[row_r.clone()].iter().map(|r| r.id).collect();
            }
        }
        let (Some(a), Some(h)) = (self.row_index(b.anchor), self.row_index(b.head)) else {
            return Vec::new();
        };
        let (lo, hi) = (a.min(h), a.max(h));
        self.rows[lo..=hi].iter().map(|r| r.id).collect()
    }

    pub fn block_roots(&self, cx: &App) -> Option<Vec<NodeId>> {
        self.block_roots_arc(cx).map(|ids| ids.to_vec())
    }

    pub(crate) fn block_roots_arc(&self, cx: &App) -> Option<std::sync::Arc<[NodeId]>> {
        self.block?;
        let s = self.session.read(cx);
        Some(std::sync::Arc::clone(&self.targets_memo(&s.ws.tree).ids))
    }

    fn block_roots_in_tree(&self, tree: &Tree) -> Vec<NodeId> {
        let Some(row_r) = self.resolve_block_ranges_in(tree).0 else {
            return Vec::new();
        };
        let mut roots = Vec::new();
        let mut active_depth: Option<u16> = None;
        let mut seen_real = NodeIdSet::default();
        for r in &self.rows[row_r] {
            if !tree.contains(r.id) {
                continue;
            }
            if active_depth.is_some_and(|d| r.depth > d) {
                continue;
            }
            active_depth = Some(r.depth);
            if seen_real.insert(tree.resolve(r.id)) {
                roots.push(r.id);
            }
        }
        roots
    }

    pub fn shift_click(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let anchor = self.block.map(|b| b.anchor).or_else(|| self.editing_node()).unwrap_or(id);
        if anchor == self.zoom {
            return;
        }
        self.set_block_only(Some(BlockSel { anchor, head: id }), cx);
        cx.notify();
    }

    /// The bullets a command acts on: the selected subtree roots, else the edited bullet.
    /// Cached per state, since menus ask once per item on every sync.
    pub fn targets(&self, cx: &App) -> Vec<NodeId> {
        self.targets_memo(&self.session.read(cx).ws.tree).ids.to_vec()
    }

    /// What the color and block-type menu checks need, worked out once per state of the targets.
    pub(crate) fn target_summary(&self, cx: &App) -> TargetSummary {
        let tree = &self.session.read(cx).ws.tree;
        let memo = self.targets_memo(tree);
        *memo.summary.get_or_init(|| TargetSummary::of(&memo.ids, tree))
    }

    fn targets_memo(&self, tree: &Tree) -> std::cell::Ref<'_, TargetsMemo> {
        let key = TargetsKey {
            revision: tree.revision(),
            rows_gen: self.rows_gen,
            zoom: self.zoom,
            block: self.block,
            editing: self.editing_node(),
        };
        if !self.targets_cache.borrow().as_ref().is_some_and(|m| m.key == key) {
            let ids = std::sync::Arc::from(self.targets_in_tree(tree));
            *self.targets_cache.borrow_mut() = Some(TargetsMemo { key, ids, summary: Default::default() });
        }
        std::cell::Ref::map(self.targets_cache.borrow(), |m| m.as_ref().expect("filled above"))
    }

    pub(super) fn targets_in_tree(&self, tree: &Tree) -> Vec<NodeId> {
        if self.block.is_some() {
            return self.block_roots_in_tree(tree);
        }
        self.editing_node().filter(|id| *id != self.zoom && tree.contains(*id)).into_iter().collect()
    }
}
