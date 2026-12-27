//! Block kinds, completion checkboxes, fold animations, and text colors.

use flowie_core::{markup, BlockKind, Caret, NodeId, NodeIdSet};
use flowie_editor::page_model::PageDepthStep;
use gpui::{App, Context, Window};

use flowie_ui::platform::prefers_reduced_motion;
use flowie_ui::ui::anim::{self, Channel};

use super::{BlockSel, Edit, NodePage, Target};

fn is_inline_query_node(tree: &flowie_core::Tree, id: NodeId) -> bool {
    tree.is_inline_query(id)
}

pub(super) fn page_depth_step(id: &str) -> Option<PageDepthStep> {
    match id {
        "outline.expand_one_level" => Some(PageDepthStep::More),
        "outline.collapse_one_level" => Some(PageDepthStep::Less),
        _ => None,
    }
}

impl NodePage {
    pub(super) fn can_step_page_depth(&self, cx: &App) -> bool {
        !self.is_composing()
            && !self.is_transient_popup_open()
            && self.search_task.is_none()
            && self.drag_state.is_none()
            && self.model.can_step_depth(&self.session.read(cx).ws.tree)
    }

    // Resume the stored outline before a user fold so the normal incremental
    // splices and undo operate on real rows, not a link's temporary projection.
    fn resume_saved_folds(&mut self, cx: &mut Context<Self>) -> Option<bool> {
        let collapsed = self.link_fold_override()?;
        self.link_folds = None;
        self.refresh(false, cx);
        if self.editing_node().is_some_and(|id| id != self.model.zoom && self.model.row_index(id).is_none()) {
            self.set_edit_only(None, cx);
        }
        cx.notify();
        Some(collapsed)
    }

    pub(super) fn step_page_depth(&mut self, step: PageDepthStep, cx: &mut Context<Self>) {
        self.resume_saved_folds(cx);
        let before = self.caret();
        if !self.session.update(cx, |s, _| self.model.step_depth(&mut s.ws.tree, step, s.hide_completed)) {
            return;
        }
        // Individual fold clicks coalesce. A whole-page step is instead one
        // explicit depth choice: undo it without consuming earlier/later clicks.
        // A macro owns its own history boundary; a no-op above must not seal one.
        let standalone = !self.session.read(cx).ws.in_transaction();
        if standalone {
            self.session.update(cx, |s, _| s.ws.history.seal_all());
        }
        if step == PageDepthStep::Less {
            if let Some(edit) = self.fold_block_and_caret(cx) {
                self.set_edit_only(Some(edit), cx);
            }
        }
        self.commit_structure(before, false, cx);
        if standalone {
            self.session.update(cx, |s, _| s.ws.history.seal_all());
        }
    }

    pub fn show_levels(&mut self, levels: usize, cx: &mut Context<Self>) {
        self.resume_saved_folds(cx);
        let before = self.caret();
        let zoom = self.model.zoom;
        if self.session.update(cx, |s, _| s.ws.tree.expand_to_level(zoom, levels)) {
            self.commit_levels(before, cx);
        }
    }

    pub fn show_subtree_levels(&mut self, roots: &[NodeId], levels: usize, cx: &mut Context<Self>) {
        self.resume_saved_folds(cx);
        let before = self.caret();
        if self.session.update(cx, |s, _| s.ws.tree.expand_subtrees_to_level(roots, levels)) {
            self.commit_levels(before, cx);
        }
    }

    /// Finish a bulk fold. A caret or selection it hides moves to the parent that still shows.
    fn commit_levels(&mut self, before: Option<Caret>, cx: &mut Context<Self>) {
        let mut parent = self.model.query.is_empty().then(|| self.fold_block_and_caret(cx)).flatten();
        // Follow the caret only when the reader was looking at it. From far away the page
        // keeps its reading anchor instead.
        let seen = before.is_some_and(|caret| self.row_on_screen(caret.node));
        if seen && parent.is_some() {
            self.set_edit_only(parent.take(), cx);
        }
        self.commit_structure(before, false, cx);
        if parent.is_some() {
            self.set_edit_only(parent, cx);
        }
        if self.editing_node().is_some_and(|id| id != self.model.zoom && self.model.row_index(id).is_none()) {
            self.set_edit_only(None, cx);
        }
    }

    /// Before the rows follow a fold: move the block selection onto rows that stay, and return
    /// the caret at the end of the parent that hides the edited row, if one does.
    fn fold_block_and_caret(&mut self, cx: &App) -> Option<Edit> {
        let tree = &self.session.read(cx).ws.tree;
        if let Some(parent) = self.editing_node().and_then(|id| self.model.folded_parent(id, tree)) {
            return Some(Edit::new(Target::Text(parent), tree.content(parent).text.len()));
        }
        if let Some(block) = self.model.block {
            let visible = |id| self.model.folded_parent(id, tree).unwrap_or(id);
            self.model.block = Some(BlockSel { anchor: visible(block.anchor), head: visible(block.head) });
        }
        None
    }

    pub fn set_fold(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let ids = self.block_roots(cx).or_else(|| self.editing_node().map(|id| vec![id])).unwrap_or_default();
        let zoom = self.model.zoom;
        if !self.model.query.is_empty() {
            let mut changed = Vec::new();
            {
                let s = self.session.read(cx);
                for id in ids {
                    let src = s.ws.tree.source(id);
                    if id != zoom && s.ws.tree.has_children(src) {
                        let flipped = if collapsed {
                            self.model.search_expanded.remove(&id) | self.model.search_expanded.remove(&src)
                        } else {
                            self.model.search_expanded.insert(id)
                        };
                        if flipped {
                            changed.push(id);
                        }
                    }
                }
            }
            if !changed.is_empty() {
                self.refresh_search_rows(&changed, true, cx);
                cx.notify();
            }
            return;
        }
        self.resume_saved_folds(cx);
        let before = self.caret();
        let changed: Vec<NodeId> = self.session.update(cx, |s, _| {
            let mut changed = Vec::new();
            for id in ids {
                let foldable = s.ws.tree.has_children(s.ws.tree.source(id)) || is_inline_query_node(&s.ws.tree, id);
                if id != zoom && foldable && s.ws.tree.node(id).collapsed != collapsed {
                    s.ws.tree.set_collapsed(id, collapsed);
                    changed.push(id);
                }
            }
            changed
        });
        if !changed.is_empty() {
            let reduced = prefers_reduced_motion(cx);
            for id in changed {
                self.anims.start_respecting(id, Channel::Fold, anim::PRESET.duration, reduced);
            }
            self.commit_structure(before, false, cx);
        }
    }

    /// A click on a row's fold arrow. The click lands outside any text, so without a caret the
    /// page would not hold keyboard focus and Undo would not reach the fold it just recorded.
    pub fn click_fold_arrow(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_none() && !self.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        self.toggle_fold(id, cx);
    }

    pub fn toggle_fold(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.model.query.is_empty() {
            let (has_kids, src) = {
                let s = self.session.read(cx);
                let src = s.ws.tree.source(id);
                (s.ws.tree.has_children(src), src)
            };
            if !has_kids {
                return;
            }
            let was_expanded = self.model.search_expanded.remove(&id) | self.model.search_expanded.remove(&src);
            if !was_expanded {
                self.model.search_expanded.insert(id);
            }
            self.refresh_search_rows(&[id], true, cx);
            cx.notify();
            return;
        }
        let visible_fold = self.resume_saved_folds(cx);
        let before = self.caret();
        let editing = self.editing_node();
        let toggled = self.session.update(cx, |s, _| {
            let foldable = s.ws.tree.has_children(s.ws.tree.source(id)) || is_inline_query_node(&s.ws.tree, id);
            if !foldable {
                return None;
            }
            let saved = s.ws.tree.node(id).collapsed;
            let collapsed = !visible_fold.unwrap_or(saved);
            if collapsed == saved {
                return None;
            }
            s.ws.tree.set_collapsed(id, collapsed);
            let reset_edit_len =
                (collapsed && editing.is_some_and(|eid| s.ws.tree.is_ancestor(id, eid))).then(|| s.ws.tree.content(id).text.len());
            Some(reset_edit_len)
        });
        let Some(reset_edit_len) = toggled else { return };
        self.anims.start_respecting(id, Channel::Fold, anim::PRESET.duration, prefers_reduced_motion(cx));
        if let Some(len) = reset_edit_len {
            self.set_edit_only(Some(Edit::new(Target::Text(id), len)), cx);
        }
        self.commit_structure(before, true, cx);
    }

    pub fn set_kind_of_targets(&mut self, kind: BlockKind, cx: &mut Context<Self>) {
        let mut ids = self.targets(cx);
        if ids.is_empty() {
            if let Some(id) = self.editing_node() {
                ids.push(id);
            }
        }
        self.set_kind_of_ids(&ids, kind, cx);
    }

    pub fn set_kind_of_ids(&mut self, ids: &[NodeId], kind: BlockKind, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        self.session.update(cx, |s, _| {
            let kind = if ids.iter().all(|id| s.ws.tree.kind(*id) == kind) { BlockKind::Bullet } else { kind };
            for &id in ids {
                s.ws.tree.set_kind(id, kind);
            }
        });
        self.commit_structure(None, false, cx);
    }

    fn recolor_targets(&mut self, pick: impl Fn(&[Option<u8>]) -> Option<u8>, cx: &mut Context<Self>) {
        if let Some(e) = self.edit.as_ref() {
            if !self.edit_allows_inline_formatting(cx) {
                return;
            }
            let text = self.edit_text(cx);
            let sel = e.sel.clone();
            if sel.is_empty() {
                let color = pick(&[self.caret_styles(&text).1]);
                self.set_caret_color(color, cx);
                return;
            }
            let range = flowie_editor::rich_edit::normalize_color_range(&text, sel);
            let colors = markup::colors_in(&text, range.clone());
            if colors.is_empty() {
                return;
            }
            let r = markup::recolor(&text, range, pick(&colors));
            if r.text == text {
                return;
            }
            let toolbar = self.toolbar_open();
            self.replace_edit_text_sealed(0..text.len(), &r.text, Some(r.range.clone()), false, cx);
            self.keep_toolbar(toolbar);
            self.close_inline();
            cx.notify();
            return;
        }

        let changed = self.session.update(cx, |s, _| {
            let mut seen = NodeIdSet::default();
            let ids: Vec<NodeId> = self
                .targets_in_tree(&s.ws.tree)
                .into_iter()
                .map(|id| s.ws.tree.source(id))
                .filter(|&id| s.ws.tree.kind(id) != BlockKind::Code && seen.insert(id))
                .collect();
            let colors: Vec<Option<u8>> = ids
                .iter()
                .flat_map(|id| {
                    let t = &s.ws.tree.node(*id).text;
                    markup::colors_in(t, 0..t.len())
                })
                .collect();
            if colors.is_empty() {
                return false;
            }
            let color = pick(&colors);
            for id in ids {
                let text = s.ws.tree.node(id).text.clone();
                let r = markup::recolor(&text, 0..text.len(), color);
                s.ws.tree.set_text(id, &r.text);
            }
            true
        });
        if changed {
            self.commit_structure(None, false, cx);
        }
    }

    /// Set the color without the menus' toggle.
    pub(super) fn apply_color(&mut self, color: Option<u8>, cx: &mut Context<Self>) {
        if let Some(c) = color {
            self.selection_toolbar.set_last_color(c);
        }
        self.recolor_targets(|_| color, cx);
    }

    pub fn set_color(&mut self, ix: Option<u8>, cx: &mut Context<Self>) {
        if let Some(c) = ix {
            self.selection_toolbar.set_last_color(c);
        }
        match ix {
            Some(c) => self.recolor_targets(|cs| if cs.iter().all(|v| *v == Some(c)) { None } else { Some(c) }, cx),
            None => self.recolor_targets(|_| None, cx),
        }
    }

    pub fn cycle_color(&mut self, cx: &mut Context<Self>) {
        self.recolor_targets(|cs| markup::next_color(cs[0]), cx);
    }

    pub fn toggle_checkbox(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let (done, src) = self.session.update(cx, |s, _| {
            let src = s.ws.tree.source(id);
            let done = !s.ws.tree.node(src).completed;
            s.ws.tree.set_completed(src, done);
            (done, src)
        });
        if done {
            self.model.search_sticky_nodes.remove(&id);
            self.model.search_sticky_nodes.remove(&src);
        }
        self.anims.start_respecting(id, Channel::Complete, anim::FLAG, prefers_reduced_motion(cx));
        // A click on a checkbox leaves the caret where it is: pass it as `before` so the commit
        // doesn't treat it as moved and scroll back to it.
        let caret = self.caret();
        self.commit_structure(caret, false, cx);
    }

    pub fn toggle_complete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let before = self.caret();
        let ids = self.block_roots(cx).or_else(|| self.editing_node().map(|id| vec![id])).unwrap_or_default();
        if ids.is_empty() {
            return;
        }
        let (done, hide_completed, completed_sources) = self.session.update(cx, |s, _| {
            let done = !ids.iter().all(|id| s.ws.tree.content(*id).completed);
            let mut completed_sources = NodeIdSet::default();
            for id in &ids {
                let src = s.ws.tree.source(*id);
                s.ws.tree.set_completed(src, done);
                completed_sources.insert(src);
            }
            (done, s.hide_completed, completed_sources)
        });
        if done {
            for id in &ids {
                self.model.search_sticky_nodes.remove(id);
            }
            for src in &completed_sources {
                self.model.search_sticky_nodes.remove(src);
            }
        }
        let reduced = prefers_reduced_motion(cx);
        for id in &ids {
            self.anims.start_respecting(*id, Channel::Complete, anim::FLAG, reduced);
        }
        let hiding = hide_completed && (self.model.query.is_empty() || !self.parse_query(&self.model.query, cx).wants_completed());
        if done && hiding {
            if let Some(Target::Text(id) | Target::Note(id)) = self.edit_target() {
                if id != self.model.zoom {
                    let next = {
                        let s = self.session.read(cx);
                        let tree = &s.ws.tree;
                        let after = self.model.row_index(id).and_then(|ix| {
                            let base_depth = self.model.rows[ix].depth;
                            let mut j = ix + 1;
                            while j < self.model.rows.len() {
                                let row = self.model.rows[j];
                                if row.depth > base_depth {
                                    j += 1;
                                    continue;
                                }
                                if completed_sources.contains(&tree.source(row.id)) {
                                    let skip_depth = row.depth;
                                    j += 1;
                                    while j < self.model.rows.len() && self.model.rows[j].depth > skip_depth {
                                        j += 1;
                                    }
                                    continue;
                                }
                                return Some(row.id);
                            }
                            None
                        });
                        after.or_else(|| {
                            let mut prev = self.neighbor(id, -1);
                            while let Some(p) = prev {
                                let mut cur = tree.resolve(p);
                                let mut hidden = false;
                                while cur != flowie_core::ROOT {
                                    if completed_sources.contains(&tree.source(cur)) {
                                        hidden = true;
                                        break;
                                    }
                                    cur = tree.parent(cur);
                                }
                                if !hidden {
                                    break;
                                }
                                prev = self.neighbor(p, -1);
                            }
                            prev
                        })
                    };
                    self.set_edit_only(next.map(|n| Edit::new(Target::Text(n), 0)), cx);
                }
            }
            self.model.block = None;
        }
        self.commit_structure(before, false, cx);
    }
}
