//! Zoom navigation, scroll restoration, live search bar, and smooth wheel scroll.

use flowie_core::{NodeId, Query, Row, SearchRole, ViewOptions, ROOT};
use gpui::{prelude::*, px, AnyElement, App, Context, Pixels, Window};

use crate::outline::search_work;
use crate::page::{NodeLinkExpansion, PageEvent, PageRoute, PageScroll, ScrollRow, ZoomOrigin};
use flowie_ui::components::outline::header::{OutlineFindBar, OutlineFindIntent};
use flowie_ui::i18n::t;
use flowie_ui::platform::prefers_reduced_motion;
use flowie_ui::ui::anim::{self, ScrollJourney, Tween};
use flowie_ui::ui::theme::ActiveTheme;

use super::{Edit, NodePage, Target, HEAD};

pub(super) struct PreparedZoom {
    from: NodeId,
    id: NodeId,
    revision: u64,
    returning: bool,
    return_child: Option<NodeId>,
    child_y: Option<Pixels>,
}

#[derive(Clone, Copy)]
pub(super) struct ChildPlacement {
    child: NodeId,
    screen_y: Option<Pixels>,
    start: gpui::ListOffset,
    has_saved_scroll: bool,
}

fn find_origin(origin: &Option<std::rc::Rc<ZoomOrigin>>, target: NodeId) -> Option<std::rc::Rc<ZoomOrigin>> {
    let mut cur = origin.as_ref();
    while let Some(o) = cur {
        if o.parent == target {
            return Some(o.clone());
        }
        cur = o.outer.as_ref();
    }
    None
}

fn find_ancestor_origin(
    origin: &Option<std::rc::Rc<ZoomOrigin>>,
    target: NodeId,
    tree: &flowie_core::Tree,
) -> Option<std::rc::Rc<ZoomOrigin>> {
    if target == ROOT {
        return None;
    }
    let mut cur = origin.as_ref();
    while let Some(o) = cur {
        if o.parent != target && tree.is_ancestor(o.parent, target) {
            return Some(o.clone());
        }
        cur = o.outer.as_ref();
    }
    None
}

// Navigate the same occurrences counted by the find bar. An ancestor, a kept row
// or a mirror's source text is not a separate search hit.
fn search_hits(rows: &[Row]) -> impl Iterator<Item = NodeId> + '_ {
    rows.iter().filter(|row| row.role == SearchRole::Match).map(|row| row.id)
}

// Keep only adjacent occurrences while counting the whole result for the toast.
// At either boundary, or if the cursor has disappeared, wrap to the opposite end.
fn adjacent_match(hits: impl Iterator<Item = NodeId>, current: Option<NodeId>, forward: bool) -> Option<(NodeId, usize, usize)> {
    let mut hits = hits.enumerate();
    let first = hits.next()?;
    let mut last = first;
    let mut target = None;
    for hit in hits {
        if forward && Some(last.1) == current {
            target = Some(hit);
        } else if !forward && Some(hit.1) == current {
            target = Some(last);
        }
        last = hit;
    }
    let (index, id) = target.unwrap_or(if forward { first } else { last });
    Some((id, index + 1, last.0 + 1))
}

// For an absent cursor the first direction picks an endpoint. Only later
// steps can be added together, including before we know the hit count.
#[derive(Clone, Copy, Default)]
struct FindSteps {
    first: Option<bool>,
    extra: isize,
}

impl FindSteps {
    fn push(&mut self, forward: bool) {
        if self.first.is_some() {
            self.extra += if forward { 1 } else { -1 };
        } else {
            self.first = Some(forward);
        }
    }
}

// Enter starts over at the first displayed match. Keep the unsplit sequence
// too: a live editor row may match even when Enter has no displayed target.
#[derive(Clone, Copy, Default)]
pub(super) struct FindKeys {
    all: FindSteps,
    after_enter: Option<FindSteps>,
}

pub(super) struct FindTarget {
    pub(super) id: NodeId,
    pub(super) position: Option<(usize, usize)>,
}

impl FindKeys {
    pub(super) fn step(&mut self, forward: bool) {
        self.all.push(forward);
        if let Some(steps) = &mut self.after_enter {
            steps.push(forward);
        }
    }

    pub(super) fn submit(&mut self) {
        self.after_enter = Some(FindSteps::default());
    }

    pub(super) fn resolve<I: Iterator<Item = NodeId>>(
        self,
        current: Option<NodeId>,
        enter: Option<NodeId>,
        hits: impl Fn() -> I,
    ) -> Option<FindTarget> {
        let (submitted, steps) = match (self.after_enter, enter) {
            (Some(steps), Some(id)) => (Some(id), steps),
            _ => (None, self.all),
        };
        let first = steps.first.and_then(|forward| adjacent_match(hits(), submitted.or(current), forward));
        let Some((id, index, total)) = first else {
            return submitted.map(|id| FindTarget { id, position: None });
        };
        let offset = ((index - 1) as isize + steps.extra).rem_euclid(total as isize) as usize;
        let id = if offset == index - 1 { id } else { hits().nth(offset)? };
        Some(FindTarget { id, position: Some((offset + 1, total)) })
    }
}

#[derive(PartialEq)]
struct FindOrigin {
    tree_id: u64,
    window: Option<gpui::AnyWindowHandle>,
    field: Option<(std::ops::Range<usize>, usize)>,
    edit: Option<super::SavedEdit>,
    block: Option<super::BlockSel>,
}

pub(super) struct PendingFind {
    keys: FindKeys,
    origin: FindOrigin,
}

/// Cache counts by the installed row generation. Context, expansion and sticky
/// rows do not count as matches, and drawing another frame is O(1).
#[derive(Default)]
pub(super) struct SearchCountCache {
    cached: Option<(u64, usize)>,
}

impl SearchCountCache {
    fn count(&mut self, generation: u64, rows: &[Row]) -> usize {
        if let Some((_, count)) = self.cached.filter(|(old, _)| *old == generation) {
            return count;
        }
        let count = search_hits(rows).count();
        self.cached = Some((generation, count));
        count
    }
}

#[derive(Default)]
pub struct WheelScroll {
    journey: ScrollJourney,
}

impl WheelScroll {
    pub fn stop(&mut self) {
        self.journey.stop();
    }

    pub fn running(&self) -> bool {
        self.journey.running()
    }

    pub fn remaining(&self) -> Pixels {
        px(self.journey.remaining())
    }

    pub fn take_remaining(&mut self) -> Pixels {
        px(self.journey.take_remaining())
    }

    pub fn push(&mut self, distance: Pixels) {
        self.journey.push(f32::from(distance));
    }

    pub fn push_with(&mut self, distance: Pixels, dur: std::time::Duration) {
        self.journey.push_with(f32::from(distance), dur);
    }

    pub fn set(&mut self, distance: Pixels) {
        self.journey.set_with(f32::from(distance), anim::SCROLL_MOTION.jump);
    }

    pub(super) fn step_with(&mut self, mut apply: impl FnMut(Pixels) -> bool) {
        self.journey.step_with(|dy| apply(px(dy)));
    }

    #[cfg(test)]
    pub(super) fn step_dt(&mut self, list: &gpui::ListState, map: &scrollmap::HeightMap, dt: f32) {
        self.step_dt_with(dt, |step| super::heights::scroll_by(map, list, step));
    }

    pub(super) fn step_dt_with(&mut self, dt: f32, mut apply: impl FnMut(Pixels) -> bool) {
        self.journey.step_dt_with(dt, |dy| apply(px(dy)));
    }
}

/// Scroll delta needed to place `caret_center_y` at 45% of `view`'s height.
pub(super) fn typewriter_scroll_delta(caret_center_y: Pixels, view: gpui::Bounds<Pixels>) -> Option<Pixels> {
    if view.size.height <= px(0.) {
        return None;
    }
    let target_y = view.top() + view.size.height * 0.45;
    let delta = caret_center_y - target_y;
    (delta.abs() >= px(1.5)).then_some(delta)
}

/// Whether clicking an internal link `[label](flowie:id)` should zoom into `id`
/// rather than locating `id` inside its parent page.
pub(crate) fn should_zoom_internal_link(tree: &flowie_core::Tree, id: NodeId) -> bool {
    if id == ROOT || !tree.contains(id) {
        return true;
    }
    tree.has_children(tree.source(id)) || tree.parent(id) == ROOT
}

#[derive(Clone)]
pub(super) struct CompletedSearch {
    pub rows_gen: u64,
    pub zoom: NodeId,
    pub tree_id: u64,
    pub content_rev: u64,
    pub hide_completed: bool,
    pub keep_visible: Option<NodeId>,
    pub query: flowie_core::search::Query,
}

impl NodePage {
    /// A breadcrumb click: zooms like [`Self::zoom_to`], and keeps filtering by the search
    /// field's text when it has any.
    pub fn zoom_to_crumb(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let searching = !self.search_field.read(cx).text().is_empty();
        self.keep_search_for = searching.then_some(id);
        self.zoom_to(id, window, cx);
    }

    pub fn zoom_to(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        if self.compact_capture {
            if self.popover.close() {
                cx.notify();
            }
            return;
        }
        let id = {
            let s = self.session.read(cx);
            if s.ws.tree.contains(id) {
                id
            } else {
                ROOT
            }
        };
        if id != self.model.zoom {
            if self.ephemeral {
                self.open_zoom(id, true, window, cx);
            } else {
                cx.emit(PageEvent::Navigate(PageRoute::Node(id)));
            }
        } else {
            self.open_zoom(id, true, window, cx);
        }
    }

    pub fn flash_nodes(&mut self, ids: impl IntoIterator<Item = NodeId>, cx: &mut Context<Self>) {
        let mut any = false;
        for id in ids {
            if self.session.read(cx).ws.tree.contains(id) {
                self.anims.start(id, anim::Channel::Flash, anim::FLASH);
                any = true;
            }
        }
        if any {
            cx.notify();
        }
    }

    /// Expand collapsed ancestors strictly between `parent` and `focus_node` so `focus_node`
    /// is visible when zoomed to `parent`. Does not add an undo step.
    pub(super) fn expand_ancestors_between(&mut self, parent: NodeId, focus_node: NodeId, cx: &mut Context<Self>) -> bool {
        self.session.update(cx, |s, _| {
            if !s.ws.tree.contains(focus_node) {
                return false;
            }
            let mut expanded = false;
            let mut cur = s.ws.tree.parent(focus_node);
            while cur != ROOT && cur != parent && s.ws.tree.contains(cur) {
                if s.ws.tree.node(cur).collapsed {
                    s.ws.tree.set_collapsed(cur, false);
                    expanded = true;
                }
                cur = s.ws.tree.parent(cur);
            }
            if expanded {
                s.ws.tree.take_journal();
                s.ws.persist();
            }
            expanded
        })
    }

    /// Open `parent` (if needed), expand any collapsed ancestors down to `focus_node`,
    /// position `focus_node` comfortably in the viewport, focus it, and flash it.
    pub fn open_and_locate(&mut self, parent: NodeId, focus_node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        self.popover.close();
        self.wheel.stop();
        let expanded = self.expand_ancestors_between(parent, focus_node, cx);
        let already_on_page = self.model.zoom == parent && self.prepared_zoom.is_none();
        if !already_on_page {
            self.open_zoom(parent, false, window, cx);
        } else if expanded {
            self.refresh(false, cx);
        }
        if !self.model.query.is_empty() && self.list_item(focus_node).is_none() {
            self.set_query(String::new(), cx);
        }
        let contains = self.session.read(cx).ws.tree.contains(focus_node);
        if contains {
            if !self.reading_mode {
                let len = {
                    let s = self.session.read(cx);
                    s.ws.tree.node(s.ws.tree.source(focus_node)).text.len()
                };
                self.begin_edit(Target::Text(focus_node), len, false, cx);
            } else {
                self.cancel_composition(None, cx);
                self.set_edit_only(None, cx);
            }
            window.focus(&self.focus, cx);
            self.child_placement = Some(ChildPlacement {
                child: focus_node,
                screen_y: None,
                start: self.list.logical_scroll_top(),
                has_saved_scroll: already_on_page,
            });
            self.flash_nodes([focus_node], cx);
        } else {
            self.cancel_composition(None, cx);
            self.set_edit_only(None, cx);
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Only an actual mirror record gets a jump. A virtual descendant's
    /// resolved ID alone does not make that child a mirror. Never follow
    /// the fallback to the mirror itself when its target was trashed.
    pub(super) fn mirror_source(&self, id: NodeId, cx: &App) -> Option<NodeId> {
        if self.compact_capture {
            return None;
        }
        let s = self.session.read(cx);
        let tree = &s.ws.tree;
        let source = tree.get(id)?.mirror;
        if source == ROOT || source.is_virtual() {
            return None;
        }
        let target = tree.get(source)?;
        (target.mirror == ROOT && !(s.hide_completed && target.completed)).then_some(source)
    }

    pub(super) fn active_mirror_source(&self, cx: &App) -> Option<NodeId> {
        if self.is_composing() {
            return None;
        }
        let id = self.model.block.map(|b| b.head).or_else(|| self.editing_node()).unwrap_or(self.model.zoom);
        self.mirror_source(id, cx)
    }

    /// Locate `id` inside its parent page (`tree.parent(id)`), revealing and pulsing it.
    pub fn locate_node(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        self.popover.close();
        let parent = {
            let s = self.session.read(cx);
            s.ws.tree.contains(id).then(|| s.ws.tree.parent(id))
        };
        let Some(parent) = parent else {
            cx.emit(PageEvent::Toast(t!("toast.bullet_deleted").to_string()));
            cx.notify();
            return;
        };
        if self.model.zoom == parent || self.ephemeral {
            self.open_and_locate(parent, id, window, cx);
        } else {
            cx.emit(PageEvent::FocusRestoreAndOpen { parent, focus_node: id });
        }
    }

    /// Open an internal `[label](flowie:id)` link: zoom when `id` has children or lives on
    /// Home (`parent == ROOT`); otherwise locate `id` inside its parent page.
    pub fn open_internal_link(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        if self.compact_capture {
            if self.popover.close() {
                cx.notify();
            }
            return;
        }
        let decision = {
            let s = self.session.read(cx);
            s.ws.tree.contains(id).then(|| should_zoom_internal_link(&s.ws.tree, id))
        };
        match decision {
            None => {
                cx.emit(PageEvent::Toast(t!("toast.bullet_deleted").to_string()));
                cx.notify();
            }
            Some(true) => self.zoom_to(id, window, cx),
            Some(false) => self.locate_node(id, window, cx),
        }
    }

    pub fn remember_scroll(&mut self) {
        if !self.model.query.is_empty() {
            return;
        }
        self.page_scrolls.insert(self.model.zoom, self.scroll_anchor());
    }

    /// Keep occurrence IDs, including virtual rows inside a mirror. Capture the old path
    /// while the outline is still here, since a removed row no longer has a tree parent.
    pub fn scroll_anchor(&self) -> PageScroll {
        let mut scroll = self.list.logical_scroll_top();
        // At an exact row boundary GPUI may report the end of the preceding row.
        while let Some(bounds) = self.list.bounds_for_item(scroll.item_ix) {
            if scroll.offset_in_item < bounds.size.height || scroll.item_ix >= self.model.display.len() + HEAD {
                break;
            }
            scroll.offset_in_item -= bounds.size.height;
            scroll.item_ix += 1;
        }
        let ix = scroll.item_ix.saturating_sub(HEAD);
        let mut nearby = Vec::new();
        let row = if scroll.item_ix < HEAD {
            ScrollRow::Header
        } else if let Some(d) = self.model.display.get(ix) {
            let mut depth = d.row.depth;
            for prev in self.model.display[..ix].iter().rev() {
                if depth == 0 {
                    break;
                }
                if !prev.leaving && prev.row.depth < depth {
                    nearby.push(prev.row.id);
                    depth = prev.row.depth;
                }
            }
            nearby.extend(self.model.display[ix + 1..].iter().find(|d| !d.leaving).map(|d| d.row.id));
            nearby.extend(self.model.display[..ix].iter().rev().find(|d| !d.leaving).map(|d| d.row.id));
            ScrollRow::Bullet(d.row.id)
        } else {
            ScrollRow::Footer
        };
        PageScroll { row, offset: scroll.offset_in_item, index: ix, nearby }
    }

    pub(super) fn resolve_anchor(&self, anchor: &PageScroll) -> gpui::ListOffset {
        let ix = match anchor.row {
            ScrollRow::Header => Some(0),
            ScrollRow::Footer => Some(self.model.display.len() + HEAD),
            ScrollRow::Bullet(id) => self.model.display_index(id).map(|ix| ix + HEAD),
        };
        if let Some(item_ix) = ix {
            return gpui::ListOffset { item_ix, offset_in_item: anchor.offset };
        }
        let row = anchor.nearby.iter().find_map(|&id| self.model.display_index(id)).or_else(|| {
            (!self.model.rows.is_empty()).then(|| {
                let ix = anchor.index.min(self.model.rows.len() - 1);
                self.model.row_to_display_index(ix)
            })
        });
        gpui::ListOffset { item_ix: row.map_or(0, |ix| ix + HEAD), offset_in_item: px(0.) }
    }

    pub(super) fn on_user_scroll(&mut self) {
        self.pending_find = None;
        self.title_settle_suppressed.set(false);
        self.restored_top = None;
        self.reveal_input_caret = false;
        self.follow_edit = 0;
        self.follow_row = None;
        self.title_settle = None;
        self.heights.note_scroll();
    }

    /// Jump to an absolute pixel offset, the way a scrollbar drag does: wheel momentum, follow
    /// state and any restored position are dropped first, so a later frame cannot pull the list
    /// back or keep the title from settling.
    pub fn scroll_to_px(&mut self, top_px: f64, drag: Option<bool>, cx: &mut Context<Self>) {
        self.jump_scroll(|max| top_px.clamp(0.0, max), drag, cx);
    }

    /// Jump to `ratio` of the page's scrollable range: see [`NodePage::scroll_to_px`].
    pub fn scroll_to_ratio(&mut self, ratio: f64, drag: Option<bool>, cx: &mut Context<Self>) {
        let ratio = ratio.clamp(0.0, 1.0);
        self.jump_scroll(|max| max * ratio, drag, cx);
    }

    fn jump_scroll(&mut self, target: impl FnOnce(f64) -> f64, drag: Option<bool>, cx: &mut Context<Self>) {
        self.wheel.stop();
        self.follow_edit = 0;
        self.on_user_scroll();
        let model = self.heights.scroll_model(&self.list, self.title_settle_suppressed.clone());
        let target = target(model.max());
        // A drag freezes the height map for its duration only; it is released in this same call so
        // height refinement never stays paused after a one-shot jump.
        let frozen = drag == Some(true);
        if frozen {
            model.drag(true);
        }
        model.set_top(target);
        if frozen {
            model.drag(false);
        }
        self.sync_scroll_top_row();
        cx.notify();
    }

    /// Scroll the list so the caret's visual line sits at 45% of the viewport height.
    pub(super) fn align_caret_typewriter(&mut self, caret_center_y: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.list.viewport_bounds();
        let Some(delta) = typewriter_scroll_delta(caret_center_y, view) else {
            return;
        };
        if delta < px(0.) && self.scroll_px(cx) <= 0.5 {
            return;
        }
        if self.config.read(cx).config().smooth_scroll && !prefers_reduced_motion(cx) {
            self.wheel.set(delta);
            cx.notify();
        } else {
            let before = self.list.logical_scroll_top();
            self.scroll_by_pixels(delta, window, cx);
            if self.list.logical_scroll_top() != before {
                window.refresh();
                cx.notify();
            }
        }
    }

    pub(super) fn restore_top(&mut self, top: gpui::ListOffset) {
        self.wheel.stop();
        self.follow_edit = 0;
        self.follow_row = None;
        self.child_placement = None;
        self.title_settle = None;
        self.restored_top = Some(top);
        self.title_settle_suppressed.set(true);
        self.heights.note_layout_reset();
        self.list.scroll_to(top);
        self.sync_scroll_top_row();
        if top.offset_in_item > px(0.) {
            // Clamp a saved offset against this row's *actual* height on its next layout.
            self.list.remeasure_items(top.item_ix..top.item_ix + 1);
        }
    }

    pub fn restore_scroll(&mut self) -> Option<NodeId> {
        if !self.model.query.is_empty() {
            return None;
        }
        let anchor = self.page_scrolls.get(&self.model.zoom)?;
        let top = self.resolve_anchor(anchor);
        self.restore_top(top);
        top.item_ix.checked_sub(HEAD).and_then(|ix| self.model.display.get(ix)).map(|d| d.row.id)
    }

    fn visible_return_target(&self, candidate: NodeId, cx: &App) -> Option<NodeId> {
        let tree = &self.session.read(cx).ws.tree;
        if self.model.resolve_display_index_in(candidate, tree).is_some() {
            return Some(candidate);
        }
        let mut cur = tree.resolve(candidate);
        while cur != ROOT && cur != self.model.zoom && tree.contains(cur) {
            cur = tree.parent(cur);
            if cur == self.model.zoom {
                break;
            }
            if self.model.resolve_display_index_in(cur, tree).is_some() {
                return Some(cur);
            }
            if self.model.zoom.is_virtual() || tree.node(self.model.zoom).mirror != ROOT {
                if let Some(&v) = self.model.virtual_rows.iter().find(|&&v| tree.resolve(v) == cur && self.model.display_index(v).is_some())
                {
                    return Some(v);
                }
            }
        }
        None
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn open_node_link(&mut self, id: NodeId, expand: NodeLinkExpansion, window: &mut Window, cx: &mut Context<Self>) {
        self.prepared_zoom = None;
        self.zoom_tween = None;
        self.menu_target = None;
        self.capsule_menu = None;
        self.popover.close();
        self.drop = None;
        self.drag_state = None;
        self.switch_zoom(id, Some(expand), cx);
        self.scroll_to_top(cx);
        window.focus(&self.focus, cx);
    }

    fn switch_zoom(&mut self, id: NodeId, link: Option<NodeLinkExpansion>, cx: &mut Context<Self>) -> PreparedZoom {
        self.remember_scroll();
        let from = self.model.zoom;
        let origin = self.zoom_origin.clone();
        let mut returning = false;
        let mut return_child = None;
        let mut child_y = None;
        if link.is_some() {
            self.zoom_origin = None;
        } else if id == from {
            self.zoom_origin = origin;
        } else if let Some(matched) = find_origin(&origin, id) {
            self.zoom_origin = matched.outer.clone();
            returning = true;
            return_child = Some(matched.entry);
            child_y = matched.screen_y;
        } else if self.session.read(cx).ws.tree.is_ancestor(id, from) {
            self.zoom_origin = find_ancestor_origin(&origin, id, &self.session.read(cx).ws.tree);
            returning = true;
        } else if let Some(ix) = self.model.display_index(id) {
            // Inside a mirror the stored tree parent belongs to the source. Keep the parent
            // occurrence from the displayed path so Up goes back through this same mirror.
            let depth = self.model.display[ix].row.depth;
            let up = if depth == 0 {
                from
            } else {
                self.model.display[..ix].iter().rev().find(|d| !d.leaving && d.row.depth < depth).map_or(from, |d| d.row.id)
            };
            let view = self.list.viewport_bounds();
            let screen_y = self
                .list
                .bounds_for_item(ix + HEAD)
                .filter(|b| b.top() < view.bottom() && b.bottom() > view.top())
                .map(|b| b.top() - view.top());
            self.zoom_origin = Some(std::rc::Rc::new(ZoomOrigin { parent: from, entry: id, up, screen_y, outer: origin }));
        } else {
            self.zoom_origin = None;
        }
        self.child_placement = None;
        self.restored_top = None;
        self.title_settle_suppressed.set(false);
        self.title_settle = None;
        self.follow_edit = 0;
        self.follow_row = None;
        self.wheel.stop();
        self.model.zoom = id;
        self.link_folds = match link {
            Some(NodeLinkExpansion::All) => Some((id, false)),
            Some(NodeLinkExpansion::None) => Some((id, true)),
            _ => None,
        };
        let keep_search = self.keep_search_for.take() == Some(id) && link.is_none();
        if id != from || link.is_some() {
            self.clear_reading_match();
            self.expanded_backlinks.clear();
            self.footer_shown = super::footer::FooterPages::default();
            self.expanded_backlink_texts.clear();
            if keep_search {
                // Filter the new level by the same search: what the field shows is the query.
                self.model.query = self.search_field.read(cx).text().to_string();
            } else {
                self.model.query.clear();
                self.search_field.update(cx, |f, cx| {
                    if !f.text().is_empty() {
                        f.set_text("", false, cx);
                    }
                });
                self.search_open = false;
                self.search_tween = None;
                self.model.highlight_terms.clear();
            }
            self.search_task = None;
            self.pending_find = None;
            self.model.search_expanded.clear();
            self.model.search_sticky_nodes.clear();
        }
        self.cancel_composition(None, cx);
        self.set_edit_only(None, cx);
        self.model.block = None;
        self.close_inline();
        self.capsule_panel = None;
        self.capsule_card = None;
        self.anims.clear();
        if link.is_none() {
            self.session.update(cx, |s, _| {
                s.see_around(id);
                s.ws.history.seal_all();
                s.ws.set_meta("zoom", &id.to_string());
            });
        }
        self.refresh_reset(cx);
        PreparedZoom { from, id, revision: self.session.read(cx).ws.tree.revision(), returning, return_child, child_y }
    }

    /// The host needs the new route and rows before it has a window. Finish the same switch
    /// in open_zoom once the window is available.
    pub fn prepare_zoom(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if id != self.model.zoom {
            self.prepared_zoom = Some(self.switch_zoom(id, None, cx));
        }
    }

    pub fn open_zoom(&mut self, id: NodeId, pick_default_caret: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = if self.session.read(cx).ws.tree.contains(id) { id } else { ROOT };
        self.menu_target = None;
        self.popover.close();
        let transition = match self.prepared_zoom.take().filter(|p| p.id == id && self.model.zoom == id) {
            Some(p) => {
                if p.revision != self.session.read(cx).ws.tree.revision() {
                    self.refresh_reset(cx);
                }
                p
            }
            None => self.switch_zoom(id, None, cx),
        };
        self.zoom_direction = if transition.returning { -1 } else { 1 };
        self.zoom_tween = (transition.from != transition.id && !prefers_reduced_motion(cx)).then(|| Tween::new(anim::ZOOM));
        let has_saved_scroll = self.model.query.is_empty() && self.page_scrolls.contains_key(&self.model.zoom);
        let top = self.restore_scroll();
        if pick_default_caret {
            let candidate = transition.return_child.unwrap_or(transition.from);
            let returned = if transition.returning && candidate != id { self.visible_return_target(candidate, cx) } else { None };
            let target = if let Some(child) = returned {
                self.child_placement =
                    Some(ChildPlacement { child, screen_y: transition.child_y, start: self.list.logical_scroll_top(), has_saved_scroll });
                Some(child)
            } else {
                top.or_else(|| self.model.rows.first().map(|r| r.id)).or_else(|| (id != ROOT).then_some(id))
            };
            let edit = target.map(|node| {
                let tree = &self.session.read(cx).ws.tree;
                Edit::new(Target::Text(node), tree.node(tree.source(node)).text.len())
            });
            self.set_edit_only(edit, cx);
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// GPUI's list anchors its *top* item. Convert a child's screen position into one such
    /// anchor using real layout for just the rows between the child and the viewport top.
    /// The regular list pass that follows can then replace every height hint without drift.
    pub(super) fn place_returned_child(&mut self, viewport: gpui::Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.child_placement.take() else { return };
        let Some(child) = ({
            let tree = &self.session.read(cx).ws.tree;
            self.list_item_in(place.child, tree)
        }) else {
            return;
        };
        let start = self.list.logical_scroll_top();
        if start != place.start || viewport.height <= px(0.) {
            return;
        }
        let width = f32::from(viewport.width);
        let child_height = px(self.measure_item_layout(child, Some(width), window, cx) as f32);
        let y = match place.screen_y {
            Some(y) => y.clamp(-(child_height - px(1.)).max(px(0.)), (viewport.height - px(1.)).max(px(0.))),
            None => {
                if place.has_saved_scroll && child >= start.item_ix {
                    let mut vis_y = -start.offset_in_item;
                    for ix in start.item_ix..child {
                        vis_y += px(self.measure_item_layout(ix, Some(width), window, cx) as f32);
                        if vis_y >= viewport.height {
                            break;
                        }
                    }
                    if vis_y >= px(0.) && vis_y + child_height <= viewport.height {
                        return;
                    }
                }
                (viewport.height / 3.).min((viewport.height - child_height).max(px(0.)))
            }
        };
        let mut top = gpui::ListOffset { item_ix: child, offset_in_item: -y };
        while top.offset_in_item < px(0.) && top.item_ix > 0 {
            top.item_ix -= 1;
            top.offset_in_item += px(self.measure_item_layout(top.item_ix, Some(width), window, cx) as f32);
        }
        top.offset_in_item = top.offset_in_item.max(px(0.));
        self.restore_top(top);
        self.title_scroll = self.scroll_px(cx);
        self.refine_around_anchor(top, window, cx);
    }

    pub fn zoom_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compact_capture {
            if self.popover.close() {
                cx.notify();
            }
            return;
        }
        let id = self.model.block.map(|b| b.head).or_else(|| self.editing_node());
        if let Some(id) = id {
            if id != self.model.zoom {
                self.zoom_to(id, window, cx);
            }
        }
    }

    pub fn zoom_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compact_capture {
            if self.popover.close() {
                cx.notify();
            }
            return;
        }
        if self.model.zoom != ROOT {
            let tree = &self.session.read(cx).ws.tree;
            let parent = self
                .zoom_origin
                .as_ref()
                .filter(|o| o.entry == self.model.zoom)
                .map(|o| o.up)
                .filter(|&p| self.model.zoom.is_virtual() && tree.contains(p))
                .unwrap_or_else(|| tree.parent(self.model.zoom));
            self.zoom_to(parent, window, cx);
        }
    }

    pub fn parse_query(&self, text: &str, cx: &App) -> Query {
        self.session.read(cx).parse_query(text)
    }

    pub fn view_options(&self, cx: &App) -> ViewOptions {
        let q = self.parse_query(&self.model.query, cx);
        let hide_completed = self.session.read(cx).hide_completed;
        let has_query = !q.is_empty();
        ViewOptions {
            hide_completed,
            query: has_query.then_some(q),
            search_expanded: if has_query && !self.model.search_expanded.is_empty() {
                std::sync::Arc::new(self.model.search_expanded.clone())
            } else {
                std::sync::Arc::default()
            },
            keep_visible: if has_query { self.editing_node().filter(|&id| self.search_keep == Some(id)) } else { None },
        }
    }

    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_find = None;
        if self.compact_capture {
            return;
        }
        self.search_field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.select_all_text(cx);
        });
        cx.notify();
    }

    pub fn set_query(&mut self, q: String, cx: &mut Context<Self>) {
        if q == self.model.query {
            return;
        }
        if self.model.query.is_empty() {
            self.remember_scroll();
        }
        self.cancel_composition(None, cx);
        self.set_block_only(None, cx);
        self.clear_reading_match();
        self.link_folds = None;
        self.model.query = q.clone();
        self.model.search_sticky_nodes.clear();
        // A new query shows what matches it. The bullet being edited stays only if it matches:
        // an edit can't go on in a bullet the results leave out.
        self.search_keep = None;
        if let Some(id) = self.editing_node().filter(|_| !q.is_empty()) {
            let query = self.parse_query(&q, cx);
            let s = self.session.read(cx);
            if s.ws.tree.contains(id) && query.matches(s.ws.tree.node(id)) {
                self.search_keep = Some(id);
            } else {
                // Keep this across further typing, including clearing the field
                // by hand. Only Escape, not a change to the filter, returns it.
                let hidden = self.edit.as_ref().map(Edit::bookmark);
                self.cancel_composition(None, cx);
                self.set_edit_only(None, cx);
                self.filtered_selection = hidden;
            }
        }
        if self.model.query.is_empty() {
            self.model.search_expanded.clear();
        }
        self.search_field.update(cx, |f, cx| {
            if f.text() != q {
                f.set_text(q, false, cx);
            }
        });
        self.pending_find = None;
        self.filter_rows(cx);
        cx.notify();
    }

    pub(super) fn filter_rows(&mut self, cx: &mut Context<Self>) {
        self.filter_rows_keeping(true, cx);
    }

    /// Read search results again across idle slices on large outlines. `reset_list` starts the
    /// list (and its heights) over, for a new query; a change under the same query keeps them
    /// and splices the rows that differ.
    pub(super) fn filter_rows_keeping(&mut self, reset_list: bool, cx: &mut Context<Self>) {
        self.search_task = None;
        let opts = self.view_options(cx);
        let tree = &self.session.read(cx).ws.tree;
        if let Some(query) = opts.query.filter(|_| tree.len() >= search_work::LARGE_OUTLINE && tree.contains(self.model.zoom)) {
            let revision = tree.revision();
            let tree_id = tree.instance_id();
            let content_rev = tree.content_rev();
            let zoom = self.model.zoom;
            let hide_completed = opts.hide_completed;
            let keep_visible = opts.keep_visible;
            let clean_search = opts.search_expanded.is_empty() && self.model.search_sticky_nodes.is_empty();
            let highlights = query.highlight_terms();

            if clean_search {
                if let Some(prev) = self.last_completed_search.as_ref().filter(|prev| {
                    prev.rows_gen == self.model.rows_gen
                        && prev.zoom == zoom
                        && prev.tree_id == tree_id
                        && prev.content_rev == content_rev
                        && prev.hide_completed == hide_completed
                        && (keep_visible.is_none() || keep_visible == prev.keep_visible)
                        && query.is_refinement_of(&prev.query, hide_completed)
                }) {
                    let prev_query = prev.query.clone();
                    let base_rows_gen = self.model.rows_gen;
                    let base_row_count = self.model.rows.len();
                    let completed_query = query.clone();
                    let mut pending = None;
                    self.search_task = Some(search_work::schedule(cx, move |this, cx| {
                        let tree = &this.session.read(cx).ws.tree;
                        if tree.instance_id() != tree_id || tree.revision() != revision || this.model.rows_gen != base_rows_gen {
                            this.filter_rows_keeping(reset_list, cx);
                            return true;
                        }
                        let rows = &this.model.rows;
                        let scan = pending.get_or_insert_with(|| {
                            flowie_core::flatten::RefineRows::new(&query, &prev_query, keep_visible, base_row_count)
                        });
                        if !search_work::run_slice(|n| scan.advance(tree, rows, n)) {
                            return false;
                        }
                        let Some(rows) = pending.take().unwrap().finish() else {
                            this.filter_rows_keeping(reset_list, cx);
                            return true;
                        };
                        this.model.highlight_terms = highlights.clone();
                        this.apply_rows(rows, false, reset_list, cx);
                        this.last_completed_search = Some(CompletedSearch {
                            rows_gen: this.model.rows_gen,
                            zoom,
                            tree_id,
                            content_rev,
                            hide_completed,
                            keep_visible,
                            query: completed_query.clone(),
                        });
                        this.finish_search(cx);
                        true
                    }));
                    return;
                }
            }

            let sticky: std::sync::Arc<std::collections::HashSet<NodeId>> = if !self.model.search_sticky_nodes.is_empty() {
                std::sync::Arc::new(self.model.search_sticky_nodes.iter().copied().collect())
            } else {
                std::sync::Arc::default()
            };
            let completed_query = query.clone();
            let mut scan = Some(
                flowie_core::flatten::FilterRows::new(tree, self.model.zoom, query, opts.hide_completed)
                    .with_expansion(opts.search_expanded.clone(), opts.keep_visible)
                    .with_sticky(sticky),
            );
            self.search_task = Some(search_work::schedule(cx, move |this, cx| {
                let tree = &this.session.read(cx).ws.tree;
                if tree.instance_id() != tree_id || tree.revision() != revision {
                    this.filter_rows_keeping(reset_list, cx);
                    return true;
                }
                if !search_work::run_slice(|n| scan.as_mut().unwrap().advance(tree, n)) {
                    return false;
                }
                let (rows, virtuals) = scan.take().unwrap().finish();
                this.session.update(cx, |s, _| s.ws.tree.add_virtuals(virtuals));
                this.model.highlight_terms = highlights.clone();
                this.apply_rows(rows, false, reset_list, cx);
                this.last_completed_search = clean_search.then(|| CompletedSearch {
                    rows_gen: this.model.rows_gen,
                    zoom,
                    tree_id,
                    content_rev,
                    hide_completed,
                    keep_visible,
                    query: completed_query.clone(),
                });
                this.finish_search(cx);
                true
            }));
        } else {
            self.last_completed_search = None;
            self.refresh_reset(cx);
            self.restore_scroll();
        }
    }

    /// Both the field event and the page command land here. Leave the list's
    /// normal scroll restoration intact; revealing a row would move the page.
    pub(super) fn dismiss_search(&mut self, cx: &mut Context<Self>) {
        let selection = self.edit.as_ref().map(Edit::bookmark).or(self.filtered_selection.take());
        self.set_query(String::new(), cx);
        if !self.reading_mode {
            let editor = selection.as_ref().and_then(|saved| self.edit_from_bookmark(saved, cx)).or_else(|| {
                let first = self.model.rows.first()?.id;
                self.session.read(cx).ws.tree.contains(first).then(|| Edit::new(Target::Text(first), 0))
            });
            self.set_edit_only(editor, cx);
        }
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
    }

    fn queue_find(&mut self, step: Option<(bool, &Window)>, cx: &App) {
        let previous = self.pending_find.take();
        let field = self.search_field.read(cx);
        if field.is_composing() || self.is_composing() {
            return;
        }
        let window = step.map(|(_, w)| w.window_handle()).or(self.focus_subs_window).or_else(|| previous.as_ref()?.origin.window);
        let in_field = step.is_some_and(|(_, w)| field.is_focused(w));
        if !in_field && step.is_some_and(|(_, w)| !self.focus.is_focused(w)) {
            return;
        }
        let origin = FindOrigin {
            tree_id: self.session.read(cx).ws.tree.instance_id(),
            window,
            field: in_field.then(|| (field.selection(), field.caret_offset())),
            edit: self.edit.as_ref().map(Edit::bookmark),
            block: self.model.block,
        };
        let mut keys = FindKeys::default();
        if let Some(mut previous) = previous {
            // The field focuses the page just before it emits Submitted.
            if step.is_none() {
                previous.origin.field = None;
            }
            previous.origin.window = previous.origin.window.or(window);
            if previous.origin == origin {
                keys = previous.keys;
            }
        }
        match step {
            Some((forward, _)) => keys.step(forward),
            None => keys.submit(),
        }
        self.pending_find = Some(PendingFind { keys, origin });
    }

    // Both the full and refinement scans install their rows before consuming
    // the intent. Do not enqueue another callback that might outlive the query.
    fn finish_search(&mut self, cx: &mut Context<Self>) {
        self.search_task = None;
        cx.notify();
        let Some(PendingFind { mut keys, origin }) = self.pending_find.take() else { return };
        if self.session.read(cx).ws.tree.instance_id() != origin.tree_id {
            // A silent tree replacement can be rescanned for Enter. Relative
            // movement belongs to the previous document, even for equal IDs.
            if keys.after_enter.is_none() {
                return;
            }
            keys = FindKeys::default();
            keys.submit();
        }
        let field = self.search_field.read(cx);
        if self.is_composing()
            || field.is_composing()
            || self.edit.as_ref().map(Edit::bookmark) != origin.edit
            || self.model.block != origin.block
            || origin.field.as_ref().is_some_and(|s| *s != (field.selection(), field.caret_offset()))
        {
            return;
        }
        let Some(target) = self.find_target(keys, cx) else { return };
        if let Some(handle) = origin.window {
            let focused = handle.update(cx, |_, window, app| {
                if !window.is_window_active() {
                    return false;
                }
                if origin.field.is_some() && self.search_field.read(app).is_focused(window) {
                    window.focus(&self.focus, app);
                    true
                } else {
                    origin.field.is_none() && self.focus.is_focused(window)
                }
            });
            if !focused.unwrap_or(false) {
                return;
            }
        }
        self.visit_match(target, false, cx);
    }

    pub(super) fn submit_search(&mut self, cx: &mut Context<Self>) {
        self.filtered_selection = None;
        if self.search_task.is_some() {
            self.queue_find(None, cx);
            return;
        }
        let empty = self.parse_query(&self.model.query, cx).is_empty();
        let tree = &self.session.read(cx).ws.tree;
        let first = if empty {
            self.model.rows.first().map(|r| r.id).filter(|&id| tree.contains(id))
        } else {
            search_hits(&self.model.rows).find(|&id| tree.contains(id))
        };
        if let Some(id) = first {
            self.visit_match(FindTarget { id, position: None }, empty, cx);
        }
    }

    pub fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_query(String::new(), cx);
        self.search_field.update(cx, |f, cx| f.focus(window, cx));
    }

    pub fn search_for(&mut self, q: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.compact_capture {
            return;
        }
        self.set_query(q.to_string(), cx);
        self.search_field.update(cx, |f, cx| f.focus(window, cx));
    }

    pub fn save_search(&mut self, cx: &mut Context<Self>) {
        let q = self.model.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        let shortcut = crate::actions::keymap::keys_for("jump", self.config.read(cx).config())
            .into_iter()
            .next()
            .map(|k| flowie_ui::platform::key_text(&k))
            .unwrap_or_default();
        self.session.update(cx, |s, cx| s.toggle_saved_search(&q, &shortcut, cx));
        cx.notify();
    }

    pub(super) fn stop_reading_reveal(&mut self) {
        if self.follow_row.is_some_and(|(id, _)| self.reading_match == Some(id)) {
            self.follow_row = None;
        }
    }

    pub(super) fn clear_reading_match(&mut self) {
        self.stop_reading_reveal();
        self.reading_match = None;
    }

    fn reveal_reading_row(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if self.reading_match.is_some() {
            // A distant row can still be off screen after the list measures its neighbors.
            self.reveal_followed(id);
        } else {
            self.reveal(id);
        }
        if !prefers_reduced_motion(cx) {
            self.flash_nodes([id], cx);
        }
    }

    pub fn jump_match(&mut self, dir: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_task.is_some() {
            self.queue_find(Some((dir > 0, window)), cx);
            return;
        }
        let mut keys = FindKeys::default();
        keys.step(dir > 0);
        if let Some(target) = self.find_target(keys, cx) {
            self.visit_match(target, false, cx);
            window.focus(&self.focus, cx);
        }
    }

    fn find_target(&mut self, keys: FindKeys, cx: &App) -> Option<FindTarget> {
        let q = self.parse_query(&self.model.query, cx);
        if q.is_empty() {
            return None;
        }
        let tree = &self.session.read(cx).ws.tree;
        let rows = &self.model.rows;
        let displayed = || search_hits(rows).filter(move |&id| tree.contains(id));
        let enter = keys.after_enter.and_then(|_| displayed().next());
        if self.reading_mode {
            let target = keys.resolve(self.reading_match, enter, displayed);
            if target.is_none() {
                self.clear_reading_match();
            }
            return target;
        }
        // Validate the completed scan once per jump, not per row or pass.
        // Enter alone uses the displayed result and needs no source checks.
        let reuse_matches = keys.all.first.is_some()
            && !rows.is_empty()
            && self.last_completed_search.as_ref().is_some_and(|prev| {
                prev.rows_gen == self.model.rows_gen
                    && prev.zoom == self.model.zoom
                    && prev.tree_id == tree.instance_id()
                    && prev.content_rev == tree.content_rev()
                    && prev.hide_completed == self.session.read(cx).hide_completed
                    && !q.has_changed_filter()
                    && prev.query == q
            });
        // A retained editor row can change. Both passes must see the same
        // instant for changed: queries, even if a burst wraps around.
        let now = flowie_core::tree::now_millis();
        keys.resolve(self.editing_node(), enter, || {
            let mut scratch = flowie_core::search::SearchScratch::default();
            let q = &q;
            rows.iter().filter_map(move |row| {
                let node = tree.get(tree.source(row.id))?;
                // Filtering tests the row itself, but editing follows a mirror to its source.
                let known = reuse_matches && row.role == SearchRole::Match && node.id == row.id;
                (known || q.matches_with(node, now, &mut scratch)).then_some(row.id)
            })
        })
    }

    fn visit_match(&mut self, target: FindTarget, empty: bool, cx: &mut Context<Self>) {
        let id = target.id;
        if self.reading_mode {
            self.reading_match = (!empty).then_some(id);
            self.reveal_reading_row(id, cx);
        } else {
            let len = self.session.read(cx).ws.tree.content(id).text.len();
            self.begin_edit(Target::Text(id), len, true, cx);
        }
        if let Some((index, total)) = target.position {
            cx.emit(PageEvent::Toast(t!("toast.match", index = index, total = total)));
        }
        cx.notify();
    }

    pub(super) fn search_openness(&mut self, window: &Window, cx: &App) -> f32 {
        let open = !self.model.query.is_empty() || self.search_field.read(cx).is_focused(window);
        if open != self.search_open {
            let from = self.current_search_openness();
            self.search_open = open;
            self.search_tween = (!prefers_reduced_motion(cx)).then(|| (Tween::new(anim::SEARCH), from));
        }
        self.current_search_openness()
    }

    fn current_search_openness(&self) -> f32 {
        let to = if self.search_open { 1. } else { 0. };
        match self.search_tween {
            Some((t, from)) => from + (to - from) * flowie_ui::ui::anim::ease_in_out(t.t()),
            None => to,
        }
    }

    pub(super) fn render_search(&mut self, opacity: Option<f32>, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(openness) = opacity else {
            return OutlineFindBar { opacity: None, width, active: false }.paint(
                None,
                cx,
                cx.listener(|this, intent: &OutlineFindIntent, window, cx| match intent {
                    OutlineFindIntent::Open => this.find(window, cx),
                }),
            );
        };
        let status = if openness < 0.75 || self.model.query.trim().is_empty() {
            None
        } else if self.search_task.is_some() {
            Some(t!("outline.searching").into())
        } else {
            let count = self.search_count.count(self.model.rows_gen, &self.model.rows);
            let label = t!("outline.search_count", count = count);
            // Leave space to type next to the clear button with enlarged UI text.
            let compact = width < (120. + 7. * label.chars().count() as f32) * theme.ui_scale;
            Some(if compact { count.to_string() } else { label }.into())
        };
        let focus = self.search_field.update(cx, |f, _| {
            // Keep the same editor and input context when the field changes rows.
            f.embedded = true;
            f.single_line_viewport = true;
            f.width_px = Some(width);
            f.status_suffix = status;
            f.focus_handle().clone()
        });
        let active = focus.is_focused(window);
        let guard_focus = focus.clone();
        OutlineFindBar { opacity: Some(openness), width, active }.paint_with_scope(
            Some((self.search_field.clone().into_any_element(), focus)),
            cx,
            cx.listener(|this, intent: &OutlineFindIntent, window, cx| match intent {
                OutlineFindIntent::Open => this.find(window, cx),
            }),
            |d| d.on_action(super::guard_outline_field_action(guard_focus)),
        )
    }

    pub fn scroll_to_top(&mut self, cx: &mut Context<Self>) {
        self.wheel.stop();
        self.follow_edit = 0;
        self.on_user_scroll();
        self.list.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: px(0.) });
        self.sync_scroll_top_row();
        cx.notify();
    }

    pub fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.wheel.stop();
        self.follow_edit = 0;
        self.on_user_scroll();
        self.list.scroll_to_end();
        self.sync_scroll_top_row();
        cx.notify();
    }

    pub(super) fn outline_page_step(&self) -> f32 {
        super::heights::Heights::page_step(&self.list, anim::SCROLL_MOTION.page_fraction)
    }

    pub(super) fn scroll_outline_page(&mut self, dir: isize, cx: &App) {
        self.on_user_scroll();
        let step = self.outline_page_step();
        if step <= 0. {
            return;
        }
        if self.config.read(cx).config().smooth_scroll && !prefers_reduced_motion(cx) {
            self.wheel.push_with(px(dir as f32 * step), anim::SCROLL_MOTION.page);
            return;
        }
        self.wheel.stop();
        if let Some(top) = self.heights.scroll_top(&self.list, self.model.zoom) {
            if self.heights.scroll_to_px(&self.list, (top + dir as f32 * step).max(0.)) {
                return;
            }
        }
        let top = -self.list.scroll_px_offset_for_scrollbar().y;
        self.list.set_offset_from_scrollbar(gpui::point(Pixels::ZERO, -(top + px(dir as f32 * step))));
    }

    pub(super) fn page_target_row(&self, from: NodeId, dir: isize) -> Option<NodeId> {
        if self.model.rows.is_empty() {
            return None;
        }
        let step = self.outline_page_step();
        if step > 0. {
            if let Some(target) = self.page_row_by_height(from, dir, step) {
                return Some(target);
            }
        }
        let cur = self.model.row_index(from)?;
        let count = (f32::from(self.list.viewport_bounds().size.height) / 30.).floor().max(1.) as isize;
        let ix = (cur as isize + dir * count).clamp(0, self.model.rows.len().saturating_sub(1) as isize) as usize;
        Some(self.model.rows[ix].id)
    }

    fn page_row_by_height(&self, from: NodeId, dir: isize, step: f32) -> Option<NodeId> {
        let from_ix = self.list_item(from)?;
        let (top, h) = self.heights.item_span(from_ix)?;
        let edge = (top + h * 0.5 + dir as f32 * step).max(0.);
        let mut target_ix = self.heights.item_at_px(edge)?;
        let first_row = HEAD;
        let last_row = self.model.display.len().checked_sub(1)? + HEAD;
        target_ix = target_ix.clamp(first_row, last_row);
        if dir > 0 {
            while target_ix < last_row && self.model.display.get(target_ix - HEAD).is_some_and(|d| d.leaving) {
                target_ix += 1;
            }
        } else {
            while target_ix > first_row && self.model.display.get(target_ix - HEAD).is_some_and(|d| d.leaving) {
                target_ix -= 1;
            }
        }
        let d = self.model.display.get(target_ix - HEAD)?;
        (!d.leaving).then_some(d.row.id)
    }

    pub(super) fn scroll_page_to_row(&mut self, dir: isize, target: NodeId) {
        self.wheel.stop();
        self.on_user_scroll();
        let Some(ix) = self.list_item(target) else { return };
        let view = super::heights::Heights::viewport_height(&self.list);
        if let Some((row_top, row_h)) = self.heights.item_span(ix) {
            if view > 0. {
                let top_px = if dir < 0 { row_top } else { (row_top + row_h - view).max(0.) };
                if self.heights.scroll_to_px(&self.list, top_px) {
                    return;
                }
            }
        }
        self.reveal(target);
    }

    pub(super) fn top_visible_row(&self) -> Option<NodeId> {
        let ix = self.list.logical_scroll_top().item_ix.saturating_sub(HEAD);
        (ix..self.model.display.len()).find(|&i| !self.model.display[i].leaving).map(|i| self.model.display[i].row.id)
    }

    pub(super) fn pane_width(&self, window: &Window, cx: &App) -> f32 {
        let win = f32::from(window.viewport_size().width);
        // Match PageHost: an overlaid directory or modal ephemeral reader takes no space from text or hit testing.
        if (!self.shares_host_sidebar && self.ephemeral) || flowie_ui::config::sidebar_drawer_width(cx.theme().ui_scale, win).is_some() {
            return win;
        }
        if let Some(w) = self.sidebar_motion_width {
            return w;
        }
        let sidebar = if let Some(w) = self.sidebar_inset_override {
            w
        } else {
            let cfg = self.config.read(cx).config();
            if cfg.sidebar_open {
                cfg.effective_sidebar_width(cx.theme().ui_scale, win)
            } else {
                0.0
            }
        };
        (win - sidebar).max(160.)
    }

    pub(super) fn column_layout_for(&self, available_w: f32, cx: &App) -> flowie_ui::ui::theme::ContentColumnLayout {
        let theme = cx.theme();
        let max_width = self.config.read(cx).config().content_width.max_px_for_theme(&theme);
        if self.compact_capture {
            flowie_ui::ui::theme::ContentColumnLayout::measure_with_gutter(available_w, max_width, 0.)
        } else {
            theme.content_column(available_w, max_width)
        }
    }

    pub(super) fn content_width(&self, window: &Window, cx: &App) -> f32 {
        let pane = self.pane_width(window, cx);
        self.column_layout_for(pane, cx).column
    }

    pub fn push_wheel(&mut self, distance: Pixels) {
        self.wheel.push(distance);
    }

    pub fn step_wheel_headless(&mut self, dt: f32, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.wheel.running() {
            return false;
        }
        let mut wheel = std::mem::take(&mut self.wheel);
        let mut moved = false;
        wheel.step_dt_with(dt, |step| {
            moved = true;
            self.scroll_by_pixels(step, window, cx)
        });
        self.wheel = wheel;
        if moved {
            self.on_user_scroll();
        }
        self.wheel.running()
    }
}

// Counting published roles is independent of GPUI, row heights and animation.
#[cfg(test)]
mod search_count_tests {
    use super::*;

    #[test]
    fn adjacent_match_counts_while_wrapping_and_handles_a_missing_cursor() {
        let [a, b, c] = [NodeId(1), NodeId(2), NodeId(3)];
        for forward in [false, true] {
            assert_eq!(adjacent_match(std::iter::empty(), None, forward), None);
            assert_eq!(adjacent_match([a].into_iter(), Some(a), forward), Some((a, 1, 1)));
        }
        for (current, next, prev) in [
            (None, (a, 1, 3), (c, 3, 3)),
            (Some(ROOT), (a, 1, 3), (c, 3, 3)),
            (Some(a), (b, 2, 3), (c, 3, 3)),
            (Some(b), (c, 3, 3), (a, 1, 3)),
            (Some(c), (a, 1, 3), (b, 2, 3)),
        ] {
            assert_eq!(adjacent_match([a, b, c].into_iter(), current, true), Some(next));
            assert_eq!(adjacent_match([a, b, c].into_iter(), current, false), Some(prev));
        }
    }

    #[test]
    fn counts_only_hits_and_invalidates_on_new_rows() {
        let hits = [
            Row { id: ROOT, depth: 0, role: SearchRole::Ancestor },
            Row { id: ROOT, depth: 1, role: SearchRole::Match },
            Row { id: ROOT, depth: 2, role: SearchRole::ExpandedDescendant },
            Row { id: ROOT, depth: 1, role: SearchRole::None },
            Row { id: ROOT, depth: 1, role: SearchRole::Match },
        ];
        let mut cache = SearchCountCache::default();
        assert_eq!(cache.count(1, &hits), 2);
        assert_eq!(cache.count(1, &[]), 2, "do not rescan within one generation");
        assert_eq!(cache.count(2, &[]), 0);
        assert_eq!(cache.count(3, &hits[..2]), 1);
    }
}
