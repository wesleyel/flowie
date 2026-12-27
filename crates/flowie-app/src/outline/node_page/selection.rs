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
        let ix = self.model.row_index(id)? as isize + delta;
        (ix >= 0).then(|| self.model.rows.get(ix as usize).map(|r| r.id)).flatten()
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
                if let (Some(first), Some(last)) = (self.model.rows.first(), self.model.rows.last()) {
                    self.set_block_only(Some(BlockSel { anchor: first.id, head: last.id }), cx);
                }
            } else {
                e.sel = 0..len;
                e.reversed = false;
            }
            cx.notify();
        } else if let (Some(first), Some(last)) = (self.model.rows.first(), self.model.rows.last()) {
            self.set_block_only(Some(BlockSel { anchor: first.id, head: last.id }), cx);
            cx.notify();
        }
    }

    pub fn up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_move(-1, cx) {
            return;
        }
        if let Some(b) = self.model.block {
            if let Some(prev) = self.neighbor(b.head, -1) {
                self.model.block = Some(BlockSel { anchor: prev, head: prev });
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
                    .or_else(|| (self.model.zoom != ROOT && self.model.rows.first().map(|r| r.id) == Some(id)).then_some(self.model.zoom));
                if let Some(prev) = prev {
                    let off = self.offset_for_col(prev, col, cx);
                    self.start_edit(Target::Text(prev), off, window, cx);
                    self.settle_caret(cx);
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
        if let Some(b) = self.model.block {
            if let Some(next) = self.neighbor(b.head, 1) {
                self.model.block = Some(BlockSel { anchor: next, head: next });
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
                let next = if id == self.model.zoom { self.model.rows.first().map(|r| r.id) } else { self.neighbor(id, 1) };
                if let Some(next) = next {
                    let off = self.offset_for_col(next, col, cx);
                    self.start_edit(Target::Text(next), off, window, cx);
                    self.settle_caret(cx);
                }
            }
            Some(Target::Note(id)) => {
                let next = if id == self.model.zoom { self.model.rows.first().map(|r| r.id) } else { self.neighbor(id, 1) };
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
        if let Some(b) = self.model.block {
            let Some(target) = self.page_target_row(b.head, dir) else { return };
            let anchor = if select { b.anchor } else { target };
            self.model.block = Some(BlockSel { anchor, head: target });
            self.scroll_page_to_row(dir, target);
            cx.notify();
            return;
        }
        let step = self.outline_page_step();
        if self.page_in_editor(dir, select, step, cx) {
            if dir != 0 && step > 0. {
                self.scroll_outline_page(dir, cx);
            }
            return;
        }
        let Some(target) = self.edit.as_ref().map(|e| e.target) else {
            if select {
                if let Some(anchor) = self.top_visible_row() {
                    let head = self.page_target_row(anchor, dir).unwrap_or(anchor);
                    self.model.block = Some(BlockSel { anchor, head });
                    self.scroll_page_to_row(dir, head);
                    cx.notify();
                    return;
                }
            }
            self.scroll_outline_page(dir, cx);
            cx.notify();
            return;
        };
        match target {
            Target::Note(id) => {
                if id == self.model.zoom {
                    if select || dir < 0 {
                        let to = if dir < 0 { 0 } else { self.edit_text(cx).len() };
                        self.move_caret(to, select, cx);
                        return;
                    }
                    let Some(first) = self.model.rows.first().map(|r| r.id) else { return };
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
                if id == self.model.zoom {
                    if select || dir < 0 {
                        let to = if dir < 0 { 0 } else { self.edit_text(cx).len() };
                        self.move_caret(to, select, cx);
                        return;
                    }
                    let Some(first) = self.model.rows.first().map(|r| r.id) else { return };
                    let target = self.page_target_row(first, dir).unwrap_or(first);
                    let off = self.offset_for_col(target, self.char_col(cx), cx);
                    self.scroll_page_to_row(dir, target);
                    self.begin_edit(Target::Text(target), off, false, cx);
                    self.settle_caret(cx);
                    return;
                }
                let target_row = self.page_target_row(id, dir);
                if target_row.is_none() || target_row == Some(id) {
                    if !select && dir < 0 && self.model.zoom != ROOT {
                        let off = self.offset_for_col(self.model.zoom, self.char_col(cx), cx);
                        self.scroll_page_to_row(dir, self.model.zoom);
                        self.begin_edit(Target::Text(self.model.zoom), off, false, cx);
                        self.settle_caret(cx);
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
                    self.settle_caret(cx);
                }
            }
        }
    }

    pub(super) fn select_block_edge(&mut self, forward: bool, extend: bool, cx: &mut Context<Self>) {
        let Some(target) = (if forward { self.model.rows.last() } else { self.model.rows.first() }).map(|r| r.id) else {
            return;
        };
        let anchor = if extend { self.model.block.map(|b| b.anchor).or_else(|| self.top_visible_row()).unwrap_or(target) } else { target };
        self.set_block_only(Some(BlockSel { anchor, head: target }), cx);
        self.reveal(target);
        cx.notify();
    }

    fn extend_block(&mut self, dir: isize, cx: &mut Context<Self>) {
        if let Some(b) = self.model.block {
            if let Some(n) = self.neighbor(b.head, dir) {
                self.model.block = Some(BlockSel { anchor: b.anchor, head: n });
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
        if id == self.model.zoom {
            return;
        }
        let head = self.neighbor(id, dir).unwrap_or(id);
        self.set_block_only(Some(BlockSel { anchor: id, head }), cx);
        cx.notify();
    }

    pub(super) fn list_item_in(&self, id: NodeId, tree: &Tree) -> Option<usize> {
        if id == self.model.zoom && id != ROOT {
            return Some(0);
        }
        self.model.resolve_display_index_in(id, tree).map(|ix| ix + super::HEAD)
    }

    fn resolve_block_ranges_in(&self, tree: &Tree) -> (Option<RangeInclusive<usize>>, Option<RangeInclusive<usize>>) {
        let Some(b) = self.model.block else {
            return (None, None);
        };
        let key = BlockRangeKey { rows_gen: self.model.rows_gen, display_gen: self.model.display_gen, block: b };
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
                .and_then(|(rg, aid, ix)| (rg == self.model.rows_gen && aid == b.anchor).then_some(ix));
            match cached {
                Some(ix) => ix,
                None => {
                    let ix = self.model.resolve_row_index_in(b.anchor, tree);
                    self.block_range_cache.borrow_mut().anchor_memo = Some((self.model.rows_gen, b.anchor, ix));
                    ix
                }
            }
        };
        let head_row = if b.head == b.anchor {
            anchor_row
        } else {
            let cached = self
                .block_range_cache
                .borrow()
                .head_memo
                .and_then(|(rg, hid, ix)| (rg == self.model.rows_gen && hid == b.head).then_some(ix));
            match cached {
                Some(ix) => ix,
                None => {
                    let ix = self.model.resolve_row_index_in(b.head, tree);
                    self.block_range_cache.borrow_mut().head_memo = Some((self.model.rows_gen, b.head, ix));
                    ix
                }
            }
        };
        let (row_range, display_range) = match (anchor_row, head_row) {
            (Some(a), Some(h)) => {
                let (lo, hi) = (a.min(h), a.max(h));
                let (d_lo, d_hi) = (self.model.row_to_display_index(lo), self.model.row_to_display_index(hi));
                (Some(lo..=hi), Some(d_lo..=d_hi))
            }
            _ => (None, None),
        };
        self.block_range_cache.borrow_mut().memo = Some((key, row_range.clone(), display_range.clone()));
        (row_range, display_range)
    }

    pub(super) fn warm_block_selection(&self, cx: &App) {
        if self.model.block.is_some() {
            let tree = &self.session.read(cx).ws.tree;
            let _ = self.resolve_block_ranges_in(tree);
        }
    }

    pub(super) fn is_display_row_block_selected(&self, display_ix: usize, cx: &App) -> bool {
        if self.model.block.is_none() {
            return false;
        }
        let tree = &self.session.read(cx).ws.tree;
        self.resolve_block_ranges_in(tree).1.is_some_and(|r| r.contains(&display_ix))
    }

    pub fn is_block_selected(&self, id: NodeId) -> bool {
        let Some(b) = self.model.block else { return false };
        let key = BlockRangeKey { rows_gen: self.model.rows_gen, display_gen: self.model.display_gen, block: b };
        if let Some((k, Some(row_r), _)) = &self.block_range_cache.borrow().memo {
            if *k == key {
                return self.model.row_index(id).is_some_and(|i| row_r.contains(&i));
            }
        }
        let (Some(a), Some(h), Some(i)) = (self.model.row_index(b.anchor), self.model.row_index(b.head), self.model.row_index(id)) else {
            return false;
        };
        a.min(h) <= i && i <= a.max(h)
    }

    fn block_rows(&self) -> &[flowie_core::Row] {
        let Some(b) = self.model.block else { return &[] };
        let key = BlockRangeKey { rows_gen: self.model.rows_gen, display_gen: self.model.display_gen, block: b };
        if let Some((k, Some(row_r), _)) = &self.block_range_cache.borrow().memo {
            if *k == key {
                return &self.model.rows[row_r.clone()];
            }
        }
        let (Some(a), Some(h)) = (self.model.row_index(b.anchor), self.model.row_index(b.head)) else {
            return &[];
        };
        &self.model.rows[a.min(h)..=a.max(h)]
    }

    pub(super) fn last_block_id(&self) -> Option<NodeId> {
        self.block_rows().last().map(|r| r.id)
    }

    pub fn block_ids(&self) -> Vec<NodeId> {
        self.block_rows().iter().map(|r| r.id).collect()
    }

    pub fn block_roots(&self, cx: &App) -> Option<Vec<NodeId>> {
        self.block_roots_arc(cx).map(|ids| ids.to_vec())
    }

    pub(crate) fn block_roots_arc(&self, cx: &App) -> Option<std::sync::Arc<[NodeId]>> {
        self.model.block?;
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
        for r in &self.model.rows[row_r] {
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
        let anchor = self.model.block.map(|b| b.anchor).or_else(|| self.editing_node()).unwrap_or(id);
        if anchor == self.model.zoom {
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
            rows_gen: self.model.rows_gen,
            zoom: self.model.zoom,
            block: self.model.block,
            editing: self.editing_node(),
        };
        if !self.targets_cache.borrow().as_ref().is_some_and(|m| m.key == key) {
            let ids = std::sync::Arc::from(self.targets_in_tree(tree));
            *self.targets_cache.borrow_mut() = Some(TargetsMemo { key, ids, summary: Default::default() });
        }
        std::cell::Ref::map(self.targets_cache.borrow(), |m| m.as_ref().expect("filled above"))
    }

    pub(super) fn targets_in_tree(&self, tree: &Tree) -> Vec<NodeId> {
        if self.model.block.is_some() {
            return self.block_roots_in_tree(tree);
        }
        self.editing_node().filter(|id| *id != self.model.zoom && tree.contains(*id)).into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use crate::services::session::DocumentSession;
    use flowie_doc::Workspace;
    use gpui::{AppContext as _, TestAppContext};

    #[gpui::test]
    fn image_picker_last_block_keeps_visible_order_and_virtual_ids_with_or_without_cache(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let source = tree.create_at(ROOT, 0, "source");
        let child = tree.create_at(source, 0, "child");
        let mirror = tree.create_mirror(source, ROOT, 1).unwrap();
        let collapsed = tree.create_at(ROOT, 2, "collapsed");
        let hidden = tree.create_at(collapsed, 0, "hidden");
        tree.set_collapsed(collapsed, true);
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        page.update(cx, |p, cx| {
            let tree = &session.read(cx).ws.tree;
            let projected = p.model.rows.iter().find(|r| r.id.is_virtual() && tree.resolve(r.id) == child).unwrap().id;
            let check = |p: &NodePage, expected| {
                assert_eq!(p.last_block_id(), expected);
                assert_eq!(p.last_block_id(), p.block_ids().last().copied());
            };
            check(p, None);
            for (anchor, head, expected) in [
                (source, child, Some(child)),
                (mirror, projected, Some(projected)),
                (projected, mirror, Some(projected)),
                (projected, projected, Some(projected)),
                (hidden, source, None),
                (source, hidden, None),
            ] {
                p.set_block_only(Some(BlockSel { anchor, head }), cx);
                check(p, expected);
                p.warm_block_selection(cx);
                check(p, expected);
            }
        });
    }
}
