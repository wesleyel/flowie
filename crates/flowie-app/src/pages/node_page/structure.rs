//! Structural editing: Enter/Return split, indent/outdent, move/mirror, delete/trash, drag & drop.

use flowie_core::{NodeId, ROOT};
use gpui::{Bounds, Context, Pixels, Window};

use crate::i18n::t;
use crate::pages::{PageEvent, INDENT, PAD_X};
use crate::ui::anim::{self, Channel};

use super::{Edit, NodePage, Target};

pub use flowie_editor::DropTarget;

/// Where "Move to…" sends bullets: an existing bullet, or a new page at the end of Home that
/// exists only if something is actually moved into it.
#[derive(Debug, Clone, PartialEq)]
pub enum MoveTarget {
    Node(NodeId),
    NewPage(String),
}

impl MoveTarget {
    /// The target bullet, creating the new page (uncommitted) when needed.
    pub fn resolve(self, tree: &mut flowie_core::Tree) -> NodeId {
        match self {
            MoveTarget::Node(id) => id,
            MoveTarget::NewPage(title) => {
                let index = tree.children(ROOT).len();
                tree.create_at(ROOT, index, &title)
            }
        }
    }
}

#[derive(Clone)]
pub struct DragNode {
    pub id: NodeId,
    pub label: String,
}

impl NodePage {
    pub fn newline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline.is_some() && self.inline_confirm(None, window, cx) {
            return;
        }
        if let Some(cap) = self.selected_capsule(cx) {
            if matches!(cap.kind, super::capsule::CapsuleKind::InternalLink { .. }) {
                let fallback = self.edit.as_ref().and_then(|e| e.bounds.map(|b| b.origin)).unwrap_or_default();
                self.open_alias_editor(cap, fallback, window, cx);
                return;
            }
        }
        if self.search_field.read(cx).is_focused(window) {
            if let Some(first) = self.rows.first().map(|r| r.id) {
                let len = self.session.read(cx).ws.tree.content(first).text.len();
                self.start_edit(Target::Text(first), len, window, cx);
            }
            return;
        }
        match self.edit.as_ref().map(|e| (e.target, e.sel.clone())) {
            Some((Target::Text(id), sel)) => {
                let before = self.caret();
                let zoom = self.zoom;
                let para_enter = self.config.read(cx).config().paragraph_enter;
                let caret = self.session.update(cx, |s, _| flowie_doc::keys::enter_with(&mut s.ws.tree, id, sel, zoom, para_enter));
                if !self.query.is_empty() {
                    let parent = self.session.read(cx).ws.tree.parent(caret.node);
                    if parent != ROOT && parent != zoom {
                        self.search_expanded.insert(parent);
                    }
                    self.search_sticky_nodes.insert(caret.node);
                    if id != zoom {
                        self.search_sticky_nodes.insert(id);
                    }
                }
                self.set_edit_only(Some(Edit::new(Target::Text(caret.node), caret.offset)), cx);
                self.commit_structure(before, false, cx);
            }
            Some((Target::Note(id), sel)) => {
                let before = self.caret();
                let zoom = self.zoom;
                let left = sel
                    .is_empty()
                    .then(|| self.session.update(cx, |s, _| flowie_doc::keys::note_enter(&mut s.ws.tree, id, sel.start, zoom)));
                match left.flatten() {
                    Some(caret) => {
                        if !self.query.is_empty() {
                            let parent = self.session.read(cx).ws.tree.parent(caret.node);
                            if parent != ROOT && parent != zoom {
                                self.search_expanded.insert(parent);
                            }
                            self.search_sticky_nodes.insert(caret.node);
                        }
                        self.set_edit_only(Some(Edit::new(Target::Text(caret.node), caret.offset)), cx);
                        self.commit_structure(before, false, cx);
                    }
                    None => self.replace_edit_text(sel, "\n", false, cx),
                }
            }
            None => self.enter_from_idle(window, cx),
        }
    }

    pub fn enter_from_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        if let Some(b) = self.block {
            let len = self.session.read(cx).ws.tree.content(b.head).text.len();
            self.start_edit(Target::Text(b.head), len, window, cx);
        } else if let Some(first) = self.rows.first().map(|r| r.id) {
            self.start_edit(Target::Text(first), 0, window, cx);
        } else {
            self.append_child_and_edit(window, cx);
        }
    }

    pub fn append_child_and_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        let reuse = {
            let s = self.session.read(cx);
            s.ws.tree.children(self.zoom).last().copied().filter(|&last| {
                let n = s.ws.tree.node(last);
                n.mirror == ROOT && n.text.is_empty() && !s.ws.tree.has_children(last)
            })
        };
        if let Some(last) = reuse {
            self.start_edit(Target::Text(last), 0, window, cx);
            return;
        }
        let before = self.caret();
        let zoom = self.zoom;
        let id = self.session.update(cx, |s, _| {
            let n = s.ws.tree.children(zoom).len();
            s.ws.tree.create_at(zoom, n, "")
        });
        self.set_edit_only(Some(Edit::new(Target::Text(id), 0)), cx);
        window.focus(&self.focus, cx);
        self.commit_structure(before, false, cx);
    }

    pub fn indent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline.is_some() && self.inline_confirm(None, window, cx) {
            return;
        }
        let before = self.caret();
        if let Some(ids) = self.block_roots(cx) {
            let zoom = self.zoom;
            let parents: Vec<NodeId> = self.session.update(cx, |s, _| {
                if ids.is_empty() || ids[0] == zoom || s.ws.tree.prev_sibling(ids[0]).is_none() {
                    return Vec::new();
                }
                let mark = s.ws.tree.journal_mark();
                let mut parents = Vec::with_capacity(ids.len());
                for &id in &ids {
                    if id == zoom || !s.ws.tree.indent(id) {
                        s.ws.tree.rollback_to(mark);
                        return Vec::new();
                    }
                    parents.push(s.ws.tree.parent(id));
                }
                parents
            });
            if !parents.is_empty() {
                if !self.query.is_empty() {
                    for parent in parents {
                        if parent != ROOT && parent != zoom {
                            self.search_expanded.insert(parent);
                        }
                    }
                    for &id in &ids {
                        self.search_sticky_nodes.insert(id);
                    }
                }
                self.commit_structure(before, false, cx);
            }
            return;
        }
        if let Some(Target::Text(id) | Target::Note(id)) = self.edit_target() {
            if id != self.zoom && self.session.update(cx, |s, _| s.ws.tree.indent(id)) {
                if !self.query.is_empty() {
                    let parent = self.session.read(cx).ws.tree.parent(id);
                    if parent != ROOT && parent != self.zoom {
                        self.search_expanded.insert(parent);
                    }
                    self.search_sticky_nodes.insert(id);
                }
                self.commit_structure(before, false, cx);
            }
        }
    }

    pub fn outdent(&mut self, cx: &mut Context<Self>) {
        let before = self.caret();
        let zoom = self.zoom;
        if let Some(ids) = self.block_roots(cx) {
            let ok = self.session.update(cx, |s, _| {
                let zoom_src = if zoom == ROOT { ROOT } else { s.ws.tree.source(zoom) };
                if ids.is_empty()
                    || !ids.iter().all(|&id| {
                        let p = s.ws.tree.parent(id);
                        p != ROOT && p != zoom && p != zoom_src
                    })
                {
                    return false;
                }
                let mark = s.ws.tree.journal_mark();
                for &id in ids.iter().rev() {
                    if !s.ws.tree.outdent(id, zoom_src) {
                        s.ws.tree.rollback_to(mark);
                        return false;
                    }
                }
                true
            });
            if ok {
                if !self.query.is_empty() {
                    for &id in &ids {
                        self.search_sticky_nodes.insert(id);
                    }
                }
                self.commit_structure(before, false, cx);
            }
            return;
        }
        if let Some(Target::Text(id) | Target::Note(id)) = self.edit_target() {
            if id != zoom
                && self.session.update(cx, |s, _| {
                    let zoom_src = if zoom == ROOT { ROOT } else { s.ws.tree.source(zoom) };
                    s.ws.tree.outdent(id, zoom_src)
                })
            {
                if !self.query.is_empty() {
                    self.search_sticky_nodes.insert(id);
                }
                self.commit_structure(before, false, cx);
            }
        }
    }

    /// Move `ids` to the end of `target` as one undo step; returns how many moved. When none can
    /// move, nothing changes (a new page is not created either).
    pub fn move_nodes_to(&mut self, ids: &[NodeId], target: MoveTarget, cx: &mut Context<Self>) -> usize {
        let fallback = ids.first().and_then(|f| {
            let ix = self.row_index(*f)?;
            ix.checked_sub(1).and_then(|i| self.rows.get(i)).map(|r| r.id)
        });
        let (moved, target_label, fallback_ok) = self.session.update(cx, |s, _| {
            let mark = s.ws.tree.journal_mark();
            let target = target.resolve(&mut s.ws.tree);
            let mut moved = 0;
            for &id in ids {
                // The palette may have stayed open while sync or an agent removed a bullet.
                if !s.ws.tree.contains(id) {
                    continue;
                }
                let n = s.ws.tree.children(target).len();
                if s.ws.tree.move_to(id, target, n) {
                    moved += 1;
                }
            }
            if moved == 0 {
                s.ws.tree.rollback_to(mark);
                return (0, String::new(), None);
            }
            s.ws.tree.set_collapsed(target, false);
            let fb = fallback.filter(|f| s.ws.tree.contains(*f));
            (moved, s.node_label(target), fb)
        });
        if moved > 0 {
            self.block = None;
            self.set_edit_only(fallback_ok.map(|f| Edit::new(Target::Text(f), 0)), cx);
            cx.emit(PageEvent::Toast(t!("toast.moved", count = moved, target = target_label)));
            self.commit_structure(None, false, cx);
        }
        moved
    }

    pub fn insert_mirror(&mut self, after: NodeId, source: NodeId, cx: &mut Context<Self>) {
        let zoom = self.zoom;
        let res = self.session.update(cx, |s, _| {
            let (parent, index) = if after == zoom {
                (zoom, s.ws.tree.children(zoom).len())
            } else {
                (s.ws.tree.parent(after), s.ws.tree.index_in_parent(after) + 1)
            };
            let created = s.ws.tree.create_mirror(source, parent, index)?;
            if after != zoom
                && s.ws.tree.node(after).text.is_empty()
                && !s.ws.tree.has_children(after)
                && s.ws.tree.node(after).mirror == ROOT
            {
                s.ws.tree.delete(after);
            }
            let len = s.ws.tree.content(source).text.len();
            Some((created, len))
        });
        match res {
            Some((m, len)) => {
                self.set_edit_only(Some(Edit::new(Target::Text(m), len)), cx);
                self.commit_structure(None, false, cx);
            }
            None => {
                cx.emit(PageEvent::Toast(t!("toast.mirror_into_self").to_string()));
                cx.notify();
            }
        }
    }

    pub fn move_up(&mut self, cx: &mut Context<Self>) {
        let before = self.caret();
        let zoom = self.zoom;
        let ids = self.block_roots(cx).or_else(|| self.editing_node().filter(|id| *id != zoom).map(|id| vec![id])).unwrap_or_default();
        let ok = self.session.update(cx, |s, _| {
            if ids.is_empty() {
                return false;
            }
            let zoom_src = if zoom == ROOT { ROOT } else { s.ws.tree.source(zoom) };
            let p = s.ws.tree.parent(ids[0]);
            if !ids[1..].iter().all(|&id| s.ws.tree.parent(id) == p) {
                return false;
            }
            let index = s.ws.tree.index_in_parent(ids[0]);
            let can_move_up = index > 0 || (p != zoom && p != zoom_src && p != ROOT && s.ws.tree.prev_sibling(p).is_some());
            if !can_move_up {
                return false;
            }
            let mark = s.ws.tree.journal_mark();
            for &id in &ids {
                if !s.ws.tree.move_up(id, zoom_src) {
                    s.ws.tree.rollback_to(mark);
                    return false;
                }
            }
            true
        });
        if ok {
            self.commit_structure(before, false, cx);
        }
    }

    pub fn move_down(&mut self, cx: &mut Context<Self>) {
        let before = self.caret();
        let zoom = self.zoom;
        let ids = self.block_roots(cx).or_else(|| self.editing_node().filter(|id| *id != zoom).map(|id| vec![id])).unwrap_or_default();
        let ok = self.session.update(cx, |s, _| {
            if ids.is_empty() {
                return false;
            }
            let zoom_src = if zoom == ROOT { ROOT } else { s.ws.tree.source(zoom) };
            let p = s.ws.tree.parent(ids[0]);
            if !ids[1..].iter().all(|&id| s.ws.tree.parent(id) == p) {
                return false;
            }
            let last = *ids.last().unwrap();
            let index = s.ws.tree.index_in_parent(last);
            let can_move_down =
                index + 1 < s.ws.tree.children(p).len() || (p != zoom && p != zoom_src && p != ROOT && s.ws.tree.next_sibling(p).is_some());
            if !can_move_down {
                return false;
            }
            let mark = s.ws.tree.journal_mark();
            for &id in ids.iter().rev() {
                if !s.ws.tree.move_down(id, zoom_src) {
                    s.ws.tree.rollback_to(mark);
                    return false;
                }
            }
            true
        });
        if ok {
            self.commit_structure(before, false, cx);
        }
    }

    pub fn delete_node(&mut self, cx: &mut Context<Self>) {
        let before = self.caret();
        let zoom = self.zoom;
        let ids = self.block_roots(cx).or_else(|| self.editing_node().filter(|id| *id != zoom).map(|id| vec![id])).unwrap_or_default();
        let Some(&first) = ids.first() else { return };
        let fallback = self.neighbor(first, -1).or_else(|| {
            let last = *ids.last().unwrap();
            let mut n = self.neighbor(last, 1);
            let s = self.session.read(cx);
            while let Some(x) = n {
                if ids.iter().any(|d| *d == x || s.ws.tree.is_ancestor(*d, x)) {
                    n = self.neighbor(x, 1);
                } else {
                    break;
                }
            }
            n
        });
        let shown = self.filter_shown(cx);
        let (hidden, fallback_edit) = self.session.update(cx, |s, _| {
            let hidden = shown.as_ref().map_or(0, |shown| {
                ids.iter().flat_map(|&id| s.ws.tree.descendants(s.ws.tree.resolve(id))).filter(|d| !shown.contains(d)).count()
            });
            for id in &ids {
                s.ws.tree.trash(*id);
            }
            let fb = fallback.filter(|f| s.ws.tree.contains(*f)).map(|f| Edit::new(Target::Text(f), s.ws.tree.content(f).text.len()));
            (hidden, fb)
        });
        if hidden > 0 {
            cx.emit(PageEvent::Toast(t!("toast.deleted_hidden", count = hidden)));
        }
        for id in &ids {
            self.search_sticky_nodes.remove(id);
        }
        self.block = None;
        self.set_edit_only(fallback_edit, cx);
        self.commit_structure(before, false, cx);
    }

    /// Duplicates the selected bullets (or the edited one) right below themselves, children
    /// included, and moves the selection or the caret onto the copies.
    pub fn duplicate_nodes(&mut self, cx: &mut Context<Self>) {
        let before = self.caret();
        let zoom = self.zoom;
        let selecting = self.block.is_some();
        let ids = self.block_roots(cx).or_else(|| self.editing_node().filter(|id| *id != zoom).map(|id| vec![id])).unwrap_or_default();
        if ids.is_empty() {
            return;
        }
        let offset = self.edit.as_ref().filter(|e| matches!(e.target, Target::Text(_))).map_or(0, |e| e.sel.start);
        let copies = self.session.update(cx, |s, _| duplicate_in(&mut s.ws.tree, &ids));
        let (Some(&first), Some(&last)) = (copies.first(), copies.last()) else { return };
        if selecting {
            self.set_block_only(Some(super::BlockSel { anchor: first, head: last }), cx);
        } else {
            let len = self.session.read(cx).ws.tree.node(self.session.read(cx).ws.tree.source(last)).text.len();
            self.set_edit_only(Some(Edit::new(Target::Text(last), offset.min(len))), cx);
        }
        self.commit_structure(before, false, cx);
        cx.emit(PageEvent::Toast(t!("toast.duplicated", count = copies.len())));
    }

    pub fn update_drop(&mut self, over: NodeId, bounds: Bounds<Pixels>, pos: gpui::Point<Pixels>, dragged: NodeId, cx: &mut Context<Self>) {
        if self.reading_mode {
            if self.drop.take().is_some() {
                cx.notify();
            }
            return;
        }
        let Some(ix) = self.row_index(over) else { return };
        let below_half = pos.y > bounds.center().y;
        let gap = if below_half { ix + 1 } else { ix };
        let above = gap.checked_sub(1).and_then(|i| self.rows.get(i)).copied();
        let below = self.rows.get(gap).copied();
        let x = f32::from(pos.x - bounds.left()) - PAD_X;
        let want = (x / INDENT).floor().max(0.0) as u16;
        let place = {
            let s = self.session.read(cx);
            flowie_doc::drop::place(&s.ws.tree, self.zoom, above.map(|a| (a.id, a.depth)), below.map(|b| b.depth), want, Some(dragged))
        };
        let target = place.map(|p| match below {
            Some(b) if !below_half || above.is_none() => {
                DropTarget { node: b.id, below: false, depth: p.depth, parent: p.parent, index: p.index }
            }
            _ => DropTarget { node: above.map_or(over, |a| a.id), below: true, depth: p.depth, parent: p.parent, index: p.index },
        });
        if self.drop != target {
            self.drop = target;
            cx.notify();
        }
    }

    pub fn clear_drop_outside_rows(&mut self, pos: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        if self.reading_mode {
            if self.drop.take().is_some() {
                cx.notify();
            }
            return;
        }
        if self.drop.is_none() {
            return;
        }
        if !self.visible_row_contains_point(pos) && self.drop.take().is_some() {
            cx.notify();
        }
    }

    fn visible_row_contains_point(&self, pos: gpui::Point<Pixels>) -> bool {
        let view = self.list.viewport_bounds();
        if !view.contains(&pos) {
            return false;
        }
        let row_end = self.display.len() + super::HEAD;
        let mut ix = self.list.logical_scroll_top().item_ix.max(super::HEAD);
        let view_bottom = view.bottom();
        while ix < row_end {
            let Some(bounds) = self.list.bounds_for_item(ix) else { break };
            if !self.display[ix - super::HEAD].leaving && bounds.contains(&pos) {
                return true;
            }
            if bounds.top() >= view_bottom {
                break;
            }
            ix += 1;
        }
        false
    }

    pub fn perform_drop(&mut self, dragged: NodeId, cx: &mut Context<Self>) {
        if self.reading_mode {
            self.drop = None;
            return;
        }
        let Some(t) = self.drop.take() else { return };
        let before = self.caret();
        let moved = self.session.update(cx, |s, _| {
            if s.ws.tree.move_to(dragged, t.parent, t.index) {
                s.ws.tree.set_collapsed(t.parent, false);
                true
            } else {
                false
            }
        });
        if moved {
            self.anims.start(dragged, Channel::Enter, anim::ROW_IN);
            self.commit_structure(before, false, cx);
        }
        cx.notify();
    }
}

/// Inserts a copy of each of `ids` (with its children) right after it. Returns the copies'
/// roots, in the order of `ids`.
pub fn duplicate_in(tree: &mut flowie_core::Tree, ids: &[NodeId]) -> Vec<NodeId> {
    tree.duplicate(ids)
}
