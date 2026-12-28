//! Structural editing: Enter/Return split, indent/outdent, move/mirror, delete/trash, drag & drop.

use flowie_core::{NodeId, ROOT};
use gpui::{Bounds, Context, Pixels, Window};

use crate::page::{OutlineGrid, PageEvent};
use flowie_ui::i18n::t;
use flowie_ui::platform::prefers_reduced_motion;
use flowie_ui::ui::anim::{self, Channel};
use flowie_ui::ui::theme::ActiveTheme;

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
    pub session: gpui::EntityId,
    pub id: NodeId,
    pub selected: bool,
    ids: std::sync::Arc<std::sync::OnceLock<std::sync::Arc<[NodeId]>>>,
    label: std::sync::Arc<std::sync::OnceLock<gpui::SharedString>>,
}

impl DragNode {
    /// Construct a lightweight O(1) drag payload whose `ids` and preview `label` are resolved
    /// lazily when a drag actually starts (or on first drag-move/drop).
    pub fn lazy(session: gpui::EntityId, id: NodeId, selected: bool) -> Self {
        Self {
            session,
            id,
            selected,
            ids: std::sync::Arc::new(std::sync::OnceLock::new()),
            label: std::sync::Arc::new(std::sync::OnceLock::new()),
        }
    }

    /// Construct a pre-resolved drag payload (used by direct callers and tests).
    pub fn eager(session: gpui::EntityId, id: NodeId, ids: Vec<NodeId>, label: impl Into<gpui::SharedString>) -> Self {
        let ids_cell = std::sync::OnceLock::new();
        let _ = ids_cell.set(std::sync::Arc::from(ids));
        let label_cell = std::sync::OnceLock::new();
        let _ = label_cell.set(label.into());
        Self { session, id, selected: false, ids: std::sync::Arc::new(ids_cell), label: std::sync::Arc::new(label_cell) }
    }

    pub fn ids(&self) -> &[NodeId] {
        self.ids.get().map_or(&[], |ids| ids.as_ref())
    }

    pub fn count(&self) -> usize {
        self.ids().len()
    }

    pub fn resolve_ids_in(&self, page: &NodePage, cx: &gpui::App) -> std::sync::Arc<[NodeId]> {
        std::sync::Arc::clone(self.ids.get_or_init(|| {
            if self.selected {
                page.block_roots_arc(cx).filter(|r| !r.is_empty()).unwrap_or_else(|| std::sync::Arc::from([self.id]))
            } else {
                std::sync::Arc::from([self.id])
            }
        }))
    }

    pub fn resolve_label_in(&self, page: &NodePage, cx: &gpui::App) -> gpui::SharedString {
        self.label
            .get_or_init(|| {
                let s = page.session.read(cx);
                let text = s.ws.tree.get(self.id).map(|_| s.ws.tree.content(self.id).text.as_str()).unwrap_or("");
                flowie_core::markup::plain_text(text).chars().take(60).collect::<String>().into()
            })
            .clone()
    }
}

const EDGE_SCROLL_ZONE: f32 = 40.0;
const EDGE_SCROLL_OUTER_BAND: f32 = 24.0;
const EDGE_SCROLL_MIN_HEIGHT: f32 = 120.0;
const EDGE_SCROLL_BASE_SPEED: f32 = 120.0;
const EDGE_SCROLL_ACCEL_SPEED: f32 = 600.0;
const EDGE_DROP_SNAP_BAND: f32 = 20.0;

#[derive(Clone, Debug)]
pub(crate) struct ActiveDragState {
    pub(crate) dragged: std::sync::Arc<[NodeId]>,
    pub(crate) last_pos: gpui::Point<Pixels>,
    pub(crate) last_key: Option<(NodeId, u64, usize, bool, u16)>,
    pub(crate) last_scroll_tick: Option<flowie_ui::platform::Instant>,
    pub(crate) scroll_blocked: bool,
    pub(crate) saw_active_drag: bool,
}

impl NodePage {
    pub fn newline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.capsule_panel.is_some() {
            self.commit_capsule_panel(false, window, cx);
            return;
        }
        if self.inline.is_some() && self.inline_confirm(None, window, cx) {
            return;
        }
        if self.math_newline(cx) {
            return;
        }
        if let Some(cap) = self.selected_capsule(cx).filter(|c| !c.kind.is_styled_text()) {
            let fallback = self.edit.as_ref().and_then(|e| e.bounds.map(|b| b.origin)).unwrap_or_default();
            self.open_capsule_panel(cap, fallback, window, cx);
            return;
        }
        if let Some((target, caret, fallback)) =
            self.edit.as_ref().filter(|e| e.sel.is_empty()).map(|e| (e.target, e.sel.start, e.bounds.map(|b| b.origin).unwrap_or_default()))
        {
            if let Some(cap) = self.capsule_for_raw(target, caret, cx).filter(|c| {
                !c.kind.is_styled_text()
                    && !matches!(c.kind, super::capsule::CapsuleKind::Math { .. })
                    && c.raw_range.start < caret
                    && caret < c.raw_range.end
            }) {
                self.open_capsule_panel(cap, fallback, window, cx);
                return;
            }
        }
        if self.search_field.read(cx).is_focused(window) {
            if let Some(first) = self.model.rows.first().map(|r| r.id) {
                let len = self.session.read(cx).ws.tree.content(first).text.len();
                self.start_edit(Target::Text(first), len, window, cx);
            }
            return;
        }
        match self.edit.as_ref().map(|e| (e.target, e.sel.clone())) {
            Some((Target::Text(id), sel)) => {
                let before = self.caret();
                let zoom = self.model.zoom;
                let para_enter = match self.config.read(cx).config().paragraph_enter {
                    crate::config::ParagraphEnter::Newline => flowie_doc::keys::ParagraphEnter::Newline,
                    crate::config::ParagraphEnter::Split => flowie_doc::keys::ParagraphEnter::Split,
                };
                let caret = self.session.update(cx, |s, _| {
                    let tree = &mut s.ws.tree;
                    if id == zoom || tree.node(id).mirror != ROOT || tree.node(id).kind == flowie_core::BlockKind::Code {
                        return flowie_doc::keys::enter_with(tree, id, sel, zoom, para_enter);
                    }
                    let src = tree.source(id);
                    let kind = tree.node(id).kind;
                    let text = tree.node(src).text.clone();
                    let split_rich = |tree: &mut flowie_core::Tree, raw: &str, range: std::ops::Range<usize>| -> flowie_core::Caret {
                        match flowie_editor::rich_edit::prepare_rich_split(raw, range) {
                            flowie_editor::rich_edit::RichSplit::AtStart { text: clean } => {
                                if clean != text {
                                    tree.set_text(id, &clean);
                                }
                                flowie_doc::keys::enter_with(tree, id, 0..0, zoom, flowie_doc::keys::ParagraphEnter::Split)
                            }
                            flowie_editor::rich_edit::RichSplit::AtEnd { text: clean } => {
                                if clean != text {
                                    tree.set_text(id, &clean);
                                }
                                let len = clean.len();
                                flowie_doc::keys::enter_with(tree, id, len..len, zoom, flowie_doc::keys::ParagraphEnter::Split)
                            }
                            flowie_editor::rich_edit::RichSplit::Middle { head, tail, tail_caret } => {
                                let list_kind = tree.node(id).kind.list_kind();
                                tree.set_text(id, &head);
                                let new = tree.create_after(id, &tail);
                                tree.set_kind(new, list_kind);
                                flowie_core::Caret::text(new, tail_caret)
                            }
                        }
                    };
                    if kind == flowie_core::BlockKind::Paragraph && para_enter == flowie_doc::keys::ParagraphEnter::Newline {
                        let start = text.floor_char_boundary(sel.start.min(text.len()));
                        let end = text.floor_char_boundary(sel.end.min(text.len())).max(start);
                        if start != end {
                            let edited = flowie_editor::rich_edit::apply_rich_edit(&text, start..end, "\n", false);
                            tree.set_text(id, &edited.text);
                            return flowie_core::Caret::text(id, edited.inserted_range.end);
                        }
                        if text.is_empty() {
                            return flowie_doc::keys::enter_with(tree, id, 0..0, zoom, para_enter);
                        }
                        if let Some(head) = text[..start].strip_suffix('\n') {
                            let split_at = head.len();
                            let joined = format!("{head}{}", &text[start..]);
                            return split_rich(tree, &joined, split_at..split_at);
                        }
                        let edited = flowie_editor::rich_edit::apply_rich_edit(&text, start..start, "\n", false);
                        tree.set_text(id, &edited.text);
                        return flowie_core::Caret::text(id, edited.inserted_range.end);
                    }
                    split_rich(tree, &text, sel)
                });
                if !self.model.query.is_empty() {
                    let parent = self.session.read(cx).ws.tree.parent(caret.node);
                    if parent != ROOT && parent != zoom {
                        self.model.search_expanded.insert(parent);
                    }
                    self.model.search_sticky_nodes.insert(caret.node);
                    if id != zoom {
                        self.model.search_sticky_nodes.insert(id);
                    }
                }
                self.set_edit_only(Some(Edit::new(Target::Text(caret.node), caret.offset)), cx);
                self.commit_structure(before, false, cx);
            }
            Some((Target::Note(id), sel)) => {
                let before = self.caret();
                let zoom = self.model.zoom;
                let left = sel
                    .is_empty()
                    .then(|| self.session.update(cx, |s, _| flowie_doc::keys::note_enter(&mut s.ws.tree, id, sel.start, zoom)));
                match left.flatten() {
                    Some(caret) => {
                        if !self.model.query.is_empty() {
                            let parent = self.session.read(cx).ws.tree.parent(caret.node);
                            if parent != ROOT && parent != zoom {
                                self.model.search_expanded.insert(parent);
                            }
                            self.model.search_sticky_nodes.insert(caret.node);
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
        if let Some(b) = self.model.block {
            let len = self.session.read(cx).ws.tree.content(b.head).text.len();
            self.start_edit(Target::Text(b.head), len, window, cx);
        } else if let Some(first) = self.model.rows.first().map(|r| r.id) {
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
            s.ws.tree.children(self.model.zoom).last().copied().filter(|&last| {
                let n = s.ws.tree.node(last);
                n.mirror == ROOT && n.text.is_empty() && !s.ws.tree.has_children(last)
            })
        };
        if let Some(last) = reuse {
            self.start_edit(Target::Text(last), 0, window, cx);
            return;
        }
        let before = self.caret();
        let zoom = self.model.zoom;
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
        if self.math_tab(false, cx) {
            return;
        }
        let before = self.caret();
        if let Some(ids) = self.block_roots(cx) {
            let zoom = self.model.zoom;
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
                if !self.model.query.is_empty() {
                    for parent in parents {
                        if parent != ROOT && parent != zoom {
                            self.model.search_expanded.insert(parent);
                        }
                    }
                    for &id in &ids {
                        self.model.search_sticky_nodes.insert(id);
                    }
                }
                self.commit_structure(before, false, cx);
            }
            return;
        }
        if let Some(Target::Text(id) | Target::Note(id)) = self.edit_target() {
            if id != self.model.zoom && self.session.update(cx, |s, _| s.ws.tree.indent(id)) {
                if !self.model.query.is_empty() {
                    let parent = self.session.read(cx).ws.tree.parent(id);
                    if parent != ROOT && parent != self.model.zoom {
                        self.model.search_expanded.insert(parent);
                    }
                    self.model.search_sticky_nodes.insert(id);
                }
                self.commit_structure(before, false, cx);
            }
        }
    }

    pub fn outdent(&mut self, cx: &mut Context<Self>) {
        if self.math_tab(true, cx) {
            return;
        }
        let before = self.caret();
        let zoom = self.model.zoom;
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
                if !self.model.query.is_empty() {
                    for &id in &ids {
                        self.model.search_sticky_nodes.insert(id);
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
                if !self.model.query.is_empty() {
                    self.model.search_sticky_nodes.insert(id);
                }
                self.commit_structure(before, false, cx);
            }
        }
    }

    /// Move `ids` to the end of `target` as one undo step; returns how many moved. When none can
    /// move, nothing changes (a new page is not created either).
    pub fn move_nodes_to(&mut self, ids: &[NodeId], target: MoveTarget, cx: &mut Context<Self>) -> usize {
        let fallback = ids.first().and_then(|f| {
            let ix = self.model.row_index(*f)?;
            ix.checked_sub(1).and_then(|i| self.model.rows.get(i)).map(|r| r.id)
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
            self.model.block = None;
            self.set_edit_only(fallback_ok.map(|f| Edit::new(Target::Text(f), 0)), cx);
            cx.emit(PageEvent::Toast(t!("toast.moved", count = moved, target = target_label)));
            self.commit_structure(None, false, cx);
        }
        moved
    }

    pub fn insert_mirror(&mut self, after: NodeId, source: NodeId, cx: &mut Context<Self>) {
        let zoom = self.model.zoom;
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
        let zoom = self.model.zoom;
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
        let zoom = self.model.zoom;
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
        let zoom = self.model.zoom;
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
            self.model.search_sticky_nodes.remove(id);
        }
        self.model.block = None;
        self.set_edit_only(fallback_edit, cx);
        self.commit_structure(before, false, cx);
    }

    /// Duplicates the selected bullets (or the edited one) right below themselves, children
    /// included, and moves the selection or the caret onto the copies.
    pub fn duplicate_nodes(&mut self, cx: &mut Context<Self>) {
        let before = self.caret();
        let zoom = self.model.zoom;
        let selecting = self.model.block.is_some();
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

    pub(super) fn make_lazy_drag_node(&self, id: NodeId, selected: bool) -> DragNode {
        DragNode::lazy(self.session.entity_id(), id, selected)
    }

    pub fn make_drag_node(&self, id: NodeId, label: String, cx: &gpui::App) -> DragNode {
        self.make_drag_node_with_selected(id, self.is_block_selected(id), label, cx)
    }

    pub(super) fn make_drag_node_with_selected(&self, id: NodeId, selected: bool, label: String, cx: &gpui::App) -> DragNode {
        let session = self.session.entity_id();
        let ids = if selected {
            let roots = self.block_roots(cx).unwrap_or_default();
            if roots.is_empty() {
                vec![id]
            } else {
                roots
            }
        } else {
            vec![id]
        };
        DragNode::eager(session, id, ids, label)
    }

    pub(crate) fn clear_active_drag_state(&mut self, cx: &mut Context<Self>) {
        self.drag_state = None;
        if self.drop.take().is_some() {
            cx.notify();
        }
    }

    fn drag_edge_scroll_velocity(&self) -> Option<f32> {
        let state = self.drag_state.as_ref()?;
        if self.reading_mode
            || !self.model.query.is_empty()
            || self.search_task.is_some()
            || self.model.rows.is_empty()
            || state.scroll_blocked
        {
            return None;
        }
        let view = self.list.viewport_bounds();
        if f32::from(view.size.height) <= EDGE_SCROLL_MIN_HEIGHT {
            return None;
        }
        let pos = state.last_pos;
        if pos.x < view.left() || pos.x > view.right() {
            return None;
        }
        let top = f32::from(view.top());
        let bottom = f32::from(view.bottom());
        let y = f32::from(pos.y);
        if y >= top - EDGE_SCROLL_OUTER_BAND && y < top + EDGE_SCROLL_ZONE {
            let dist = (y - top).max(0.0);
            let t = ((EDGE_SCROLL_ZONE - dist) / EDGE_SCROLL_ZONE).clamp(0.0, 1.0);
            if t > 0.0 {
                return Some(-(EDGE_SCROLL_BASE_SPEED + EDGE_SCROLL_ACCEL_SPEED * t * t));
            }
        }
        if y <= bottom + EDGE_SCROLL_OUTER_BAND && y > bottom - EDGE_SCROLL_ZONE {
            let dist = (bottom - y).max(0.0);
            let t = ((EDGE_SCROLL_ZONE - dist) / EDGE_SCROLL_ZONE).clamp(0.0, 1.0);
            if t > 0.0 {
                return Some(EDGE_SCROLL_BASE_SPEED + EDGE_SCROLL_ACCEL_SPEED * t * t);
            }
        }
        None
    }

    pub(super) fn is_drag_auto_scrolling(&self, cx: &gpui::App) -> bool {
        cx.has_active_drag() && self.drag_edge_scroll_velocity().is_some()
    }

    pub(super) fn step_drag_auto_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(vel) = self.drag_edge_scroll_velocity() else {
            if let Some(state) = self.drag_state.as_mut() {
                state.last_scroll_tick = None;
            }
            return false;
        };
        let now = flowie_ui::platform::Instant::now();
        let dt = self
            .drag_state
            .as_ref()
            .and_then(|s| s.last_scroll_tick)
            .map_or(1.0 / 60.0, |prev| now.duration_since(prev).as_secs_f32().clamp(1.0 / 240.0, 0.05));
        if let Some(state) = self.drag_state.as_mut() {
            state.last_scroll_tick = Some(now);
        }
        let delta = gpui::px(vel * dt);
        let before = self.list.logical_scroll_top();
        let can_continue = self.scroll_by_pixels(delta, window, cx);
        let after = self.list.logical_scroll_top();
        let moved = after != before;
        if !moved && !can_continue {
            if let Some(state) = self.drag_state.as_mut() {
                state.scroll_blocked = true;
            }
        }
        moved
    }

    pub fn update_drop_for_drag(&mut self, drag: &DragNode, pos: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        if drag.session != self.session.entity_id() {
            self.clear_active_drag_state(cx);
            return;
        }
        let ids = drag.resolve_ids_in(self, cx);
        self.update_drop_at_point(pos, &ids, cx);
    }

    pub fn perform_drop_drag(&mut self, drag: &DragNode, cx: &mut Context<Self>) {
        if drag.session != self.session.entity_id() {
            self.clear_active_drag_state(cx);
            return;
        }
        let ids = drag.resolve_ids_in(self, cx);
        self.perform_drop_nodes(Some(drag.session), &ids, cx);
    }

    pub fn update_drop_at_point(&mut self, pos: gpui::Point<Pixels>, dragged: &[NodeId], cx: &mut Context<Self>) {
        let changed = self.sync_drop_at_point(pos, dragged, cx);
        let needs_scroll_wake =
            self.drag_edge_scroll_velocity().is_some() && self.drag_state.as_ref().is_some_and(|s| s.last_scroll_tick.is_none());
        if changed || needs_scroll_wake {
            cx.notify();
        }
    }

    pub(super) fn sync_drop_at_point(&mut self, pos: gpui::Point<Pixels>, dragged: &[NodeId], cx: &gpui::App) -> bool {
        if self.reading_mode
            || !self.model.query.is_empty()
            || self.search_task.is_some()
            || self.model.rows.is_empty()
            || dragged.is_empty()
        {
            self.drag_state = None;
            return self.drop.take().is_some();
        }
        let view = self.list.viewport_bounds();
        let active_drag = cx.has_active_drag();
        let state = self.drag_state.get_or_insert_with(|| ActiveDragState {
            dragged: std::sync::Arc::from(dragged),
            last_pos: pos,
            last_key: None,
            last_scroll_tick: None,
            scroll_blocked: false,
            saw_active_drag: active_drag,
        });
        state.saw_active_drag |= active_drag;
        if &*state.dragged != dragged {
            state.dragged = std::sync::Arc::from(dragged);
            state.last_key = None;
            state.scroll_blocked = false;
        }
        if state.last_pos != pos {
            state.last_pos = pos;
            state.scroll_blocked = false;
        }
        if self.drag_edge_scroll_velocity().is_none() {
            if let Some(state) = self.drag_state.as_mut() {
                state.last_scroll_tick = None;
            }
        }
        if !view.contains(&pos) {
            if let Some(state) = self.drag_state.as_mut() {
                state.last_key = None;
            }
            return self.drop.take().is_some();
        }

        let list_w = f32::from(view.size.width);
        let col = self.column_layout_for(list_w, cx);
        let col_left = f32::from(view.left()) + col.left;
        let column = col.column;
        let grid = OutlineGrid::new(column, &cx.theme().content);

        let start_ix = self.list.logical_scroll_top().item_ix.max(super::HEAD);
        let row_end = (super::HEAD + self.model.display.len()).min(self.list.item_count());
        let mut leaving_cur = self.model.leaving_indices.partition_point(|&l| l < start_ix - super::HEAD);
        let mut first_live: Option<(usize, Bounds<Pixels>)> = None;
        let mut last_live: Option<(usize, Bounds<Pixels>)> = None;
        let mut hit: Option<(usize, bool)> = None;

        for ix in start_ix..row_end {
            let d_ix = ix - super::HEAD;
            while leaving_cur < self.model.leaving_indices.len() && self.model.leaving_indices[leaving_cur] < d_ix {
                leaving_cur += 1;
            }
            if leaving_cur < self.model.leaving_indices.len() && self.model.leaving_indices[leaving_cur] == d_ix {
                leaving_cur += 1;
                continue;
            }
            let Some(bounds) = self.list.bounds_for_item(ix) else { break };
            if bounds.top() >= view.bottom() {
                break;
            }
            let row_ix = d_ix - leaving_cur;
            if first_live.is_none() {
                first_live = Some((row_ix, bounds));
            }
            last_live = Some((row_ix, bounds));
            if pos.y >= bounds.top() && pos.y <= bounds.bottom() {
                hit = Some((row_ix, pos.y > bounds.center().y));
                break;
            }
        }

        if hit.is_none() {
            if let Some((0, fb)) = first_live {
                if pos.y < fb.top() && pos.y >= fb.top() - gpui::px(EDGE_DROP_SNAP_BAND) {
                    hit = Some((0, false));
                }
            }
        }
        if hit.is_none() {
            if let Some((last_row_ix, lb)) = last_live {
                if last_row_ix + 1 == self.model.rows.len() && pos.y > lb.bottom() && pos.y <= lb.bottom() + gpui::px(EDGE_DROP_SNAP_BAND) {
                    hit = Some((last_row_ix, true));
                }
            }
        }

        let Some((row_ix, below_half)) = hit else {
            if let Some(state) = self.drag_state.as_mut() {
                state.last_key = None;
            }
            return self.drop.take().is_some();
        };

        let gap = if below_half { row_ix + 1 } else { row_ix };
        let above = gap.checked_sub(1).and_then(|i| self.model.rows.get(i)).copied();
        let want = grid.drop_depth_after(above.map_or(0, |a| a.depth), f32::from(pos.x) - col_left);
        let key = (self.model.zoom, self.model.rows_gen, row_ix, below_half, want);
        if self.drag_state.as_ref().is_some_and(|s| s.last_key == Some(key)) {
            return false;
        }
        if let Some(state) = self.drag_state.as_mut() {
            state.last_key = Some(key);
        }

        let below = self.model.rows.get(gap).copied();
        // The document resolver computes the child limit as depth + 1.
        let place = if above.is_some_and(|a| a.depth == u16::MAX) {
            None
        } else {
            let s = self.session.read(cx);
            flowie_doc::drop::place_in_rows(&s.ws.tree, self.model.zoom, &self.model.rows, gap, want, dragged)
        };
        let over = self.model.rows[row_ix].id;
        let target = place.map(|p| match below {
            Some(b) if !below_half || above.is_none() => {
                DropTarget { node: b.id, below: false, depth: p.depth, parent: p.parent, index: p.index }
            }
            _ => DropTarget { node: above.map_or(over, |a| a.id), below: true, depth: p.depth, parent: p.parent, index: p.index },
        });
        if self.drop != target {
            self.drop = target;
            true
        } else {
            false
        }
    }

    pub fn perform_drop(&mut self, dragged: NodeId, cx: &mut Context<Self>) {
        self.perform_drop_nodes(None, &[dragged], cx);
    }

    pub fn perform_drop_nodes(&mut self, session: Option<gpui::EntityId>, dragged: &[NodeId], cx: &mut Context<Self>) {
        self.drag_state = None;
        if self.reading_mode
            || !self.model.query.is_empty()
            || self.search_task.is_some()
            || dragged.is_empty()
            || session.is_some_and(|sid| sid != self.session.entity_id())
        {
            if self.drop.take().is_some() {
                cx.notify();
            }
            return;
        }
        let Some(t) = self.drop.take() else { return };
        if self.reconcile_with_tree(cx) {
            self.refresh_reset(cx);
            cx.notify();
            return;
        }
        let was_block_drag = dragged.len() > 1 || self.model.block.is_some_and(|_| dragged.iter().all(|&id| self.is_block_selected(id)));
        if !was_block_drag && self.model.block.is_some() {
            self.set_block_only(None, cx);
        }
        self.cancel_composition(None, cx);
        let old_edit_target = self.edit.as_mut().map(|e| {
            e.marked = None;
            e.bounds = None;
            e.layout = None;
            e.cached_map = None;
            e.target
        });
        let before = self.caret();
        let moved_real: Vec<NodeId> = {
            let mut seen = flowie_core::NodeIdSet::default();
            let tree = &self.session.read(cx).ws.tree;
            dragged.iter().map(|&d| tree.resolve(d)).filter(|&r| seen.insert(r)).collect()
        };
        let moved = self.session.update(cx, |s, _| {
            if t.parent != ROOT && !s.ws.tree.contains(t.parent) {
                return false;
            }
            flowie_doc::drop::apply_drop(
                &mut s.ws.tree,
                dragged,
                flowie_doc::drop::Place { parent: t.parent, index: t.index, depth: t.depth },
            )
        });
        if moved {
            if moved_real.len() <= 20 {
                let reduced = prefers_reduced_motion(cx);
                for &id in &moved_real {
                    self.anims.start_respecting(id, Channel::Enter, anim::ROW_IN, reduced);
                }
            }
            self.commit_structure(before, false, cx);
            if let Some(old_target) = old_edit_target {
                let old_id = old_target.node();
                if old_id != self.model.zoom && self.model.row_index(old_id).is_none() {
                    let remapped = {
                        let tree = &self.session.read(cx).ws.tree;
                        let real = tree.resolve(old_id);
                        self.model.rows.iter().find(|r| tree.resolve(r.id) == real).map(|r| match old_target {
                            Target::Text(_) => Target::Text(r.id),
                            Target::Note(_) => Target::Note(r.id),
                        })
                    };
                    match remapped {
                        Some(new_target) => {
                            if let Some(e) = self.edit.as_mut() {
                                e.target = new_target;
                            }
                            self.session.update(cx, |s, _| s.set_editing_node(Some(new_target.node())));
                        }
                        None => {
                            self.set_edit_only(None, cx);
                        }
                    }
                }
            }
            if moved_real.len() <= 20 && (t.parent.is_virtual() || self.model.zoom.is_virtual()) {
                let reduced = prefers_reduced_motion(cx);
                let tree = &self.session.read(cx).ws.tree;
                for &vid in &self.model.virtual_rows {
                    if moved_real.contains(&tree.resolve(vid)) {
                        self.anims.start_respecting(vid, Channel::Enter, anim::ROW_IN, reduced);
                    }
                }
            }
            if was_block_drag {
                let mut min_ix: Option<usize> = None;
                let mut max_ix: Option<usize> = None;
                if t.parent.is_virtual() || self.model.zoom.is_virtual() {
                    let tree = &self.session.read(cx).ws.tree;
                    let min_row = if t.parent == self.model.zoom { 0 } else { self.model.row_index(t.parent).unwrap_or(0) };
                    for &vid in &self.model.virtual_rows {
                        if moved_real.contains(&tree.resolve(vid)) {
                            if let Some(ix) = self.model.row_index(vid) {
                                if ix >= min_row {
                                    min_ix = Some(min_ix.map_or(ix, |m| m.min(ix)));
                                    max_ix = Some(max_ix.map_or(ix, |m| m.max(ix)));
                                }
                            }
                        }
                    }
                }
                if min_ix.is_none() {
                    for &id in &moved_real {
                        if let Some(ix) = self.model.row_index(id) {
                            min_ix = Some(min_ix.map_or(ix, |m| m.min(ix)));
                            max_ix = Some(max_ix.map_or(ix, |m| m.max(ix)));
                        }
                    }
                }
                if let (Some(lo), Some(hi)) = (min_ix, max_ix) {
                    let first = self.model.rows[lo].id;
                    let last = self.model.rows[hi].id;
                    self.set_block_only(Some(super::BlockSel { anchor: first, head: last }), cx);
                }
            }
        }
        cx.notify();
    }
}

/// Inserts a copy of each of `ids` (with its children) right after it. Returns the copies'
/// roots, in the order of `ids`.
pub fn duplicate_in(tree: &mut flowie_core::Tree, ids: &[NodeId]) -> Vec<NodeId> {
    tree.duplicate(ids)
}
