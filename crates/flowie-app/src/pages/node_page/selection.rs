//! Row-to-row motion and multi-row block selection.

use std::collections::HashSet;

use flowie_core::{BlockKind, NodeId, Tree, ROOT};
use gpui::{App, Context, Window};

use crate::text::rich::EditMap;

use super::{BlockSel, NodePage, Target};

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
        let text = &s.ws.tree.node(s.ws.tree.source(row)).text;
        let code = s.ws.tree.node(row).kind == BlockKind::Code;
        EditMap::new(text, code).offset_for_column(text, col)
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
                if let Some(next) = self.neighbor(id, 1) {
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
        let Target::Text(id) = e.target else { return };
        let len = self.edit_text(cx).len();
        let at_edge = if dir < 0 { e.sel.start == 0 && e.sel.end == e.caret() && e.caret() == 0 } else { e.caret() == len };
        if !at_edge && (dir >= 0 || e.caret() != 0) {
            let to = if dir < 0 { 0 } else { len };
            self.move_caret(to, true, cx);
            return;
        }
        if id == self.zoom {
            return;
        }
        let head = self.neighbor(id, dir).unwrap_or(id);
        self.set_block_only(Some(BlockSel { anchor: id, head }), cx);
        cx.notify();
    }

    pub fn is_block_selected(&self, id: NodeId) -> bool {
        let Some(b) = self.block else { return false };
        let (Some(a), Some(h), Some(i)) = (self.row_index(b.anchor), self.row_index(b.head), self.row_index(id)) else {
            return false;
        };
        a.min(h) <= i && i <= a.max(h)
    }

    pub fn block_ids(&self) -> Vec<NodeId> {
        let Some(b) = self.block else { return Vec::new() };
        let (Some(a), Some(h)) = (self.row_index(b.anchor), self.row_index(b.head)) else {
            return Vec::new();
        };
        let (lo, hi) = (a.min(h), a.max(h));
        self.rows[lo..=hi].iter().map(|r| r.id).collect()
    }

    pub fn block_roots(&self, cx: &App) -> Option<Vec<NodeId>> {
        self.block?;
        let s = self.session.read(cx);
        Some(self.block_roots_in_tree(&s.ws.tree))
    }

    fn block_roots_in_tree(&self, tree: &Tree) -> Vec<NodeId> {
        let ids = self.block_ids();
        let set: HashSet<NodeId> = ids.iter().copied().collect();
        ids.into_iter().filter(|id| !tree.ancestors(*id).iter().any(|a| set.contains(a))).collect()
    }

    pub fn shift_click(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let anchor = self.block.map(|b| b.anchor).or_else(|| self.editing_node()).unwrap_or(id);
        if anchor == self.zoom {
            return;
        }
        self.set_block_only(Some(BlockSel { anchor, head: id }), cx);
        cx.notify();
    }

    pub(crate) fn targets(&self, cx: &App) -> Vec<NodeId> {
        if self.block.is_some() {
            return self.block_roots(cx).unwrap_or_default();
        }
        self.editing_node().filter(|id| *id != self.zoom).into_iter().collect()
    }

    pub(super) fn targets_in_tree(&self, tree: &Tree) -> Vec<NodeId> {
        if self.block.is_some() {
            return self.block_roots_in_tree(tree);
        }
        self.editing_node().filter(|id| *id != self.zoom).into_iter().collect()
    }
}
