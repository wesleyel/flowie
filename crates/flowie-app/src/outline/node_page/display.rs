//! Flattened display rows, list diffing/splicing, row animations, and reveal/follow.

use std::cell::OnceCell;
use std::ops::Range;

use flowie_core::tree::Change;
use flowie_core::{merge_leaving, DisplayRow, NodeId, NodeIdMap, NodeIdSet, Row, ROOT};
use gpui::{px, App};

use crate::page::row_metrics_with;
use flowie_ui::platform::prefers_reduced_motion;
use flowie_ui::ui::anim::{self, Channel};
use flowie_ui::ui::theme::ActiveTheme;

use flowie_editor::page_refresh::{RowPlan, SearchRefresh, MAX_SPLICES};
use flowie_editor::row_find::{changed_ranges, find_insert_pos_excluding, sample_indices};

use super::heights::row_text_width;
use super::{NodePage, HEAD};

const MAX_ANIMATED_ROWS: usize = 150;
const BULK_ROWS: usize = 200;
const HINT_SAMPLE: usize = 64;
/// Most changes one edit can list and still splice the page's rows rather than read them again.
pub(super) const MAX_SPLICED_CHANGES: usize = 4096;

impl NodePage {
    pub(super) fn link_fold_override(&self) -> Option<bool> {
        self.link_folds.filter(|(root, _)| *root == self.model.zoom && self.model.query.is_empty()).map(|(_, collapsed)| collapsed)
    }

    pub fn refresh(&mut self, animate: bool, cx: &mut App) {
        self.refresh_with(animate, false, cx);
    }

    pub fn refresh_reset(&mut self, cx: &mut App) {
        self.refresh_with(false, true, cx);
    }

    fn refresh_with(&mut self, animate: bool, mut reset_list: bool, cx: &mut App) {
        #[cfg(test)]
        {
            self.full_refreshes += 1;
        }
        self.search_task = None;
        self.pending_find = None;
        let zoom_missing = {
            let s = self.session.read(cx);
            self.model.zoom != ROOT && !s.ws.tree.contains(self.model.zoom)
        };
        if zoom_missing {
            self.model.zoom = ROOT;
            self.model.search_expanded.clear();
            self.model.search_sticky_nodes.clear();
            reset_list = true;
        }
        let opts = self.view_options(cx);
        self.model.highlight_terms = opts.query.as_ref().map(|q| q.highlight_terms()).unwrap_or_default();
        let sticky: std::sync::Arc<std::collections::HashSet<NodeId>> =
            if opts.query.is_some() && !self.model.search_sticky_nodes.is_empty() {
                std::sync::Arc::new(self.model.search_sticky_nodes.iter().copied().collect())
            } else {
                std::sync::Arc::default()
            };
        let new_rows = self.session.update(cx, |s, _| {
            let (rows, virtuals) = match &opts.query {
                Some(q) if !q.is_empty() => {
                    let mut scan = flowie_core::flatten::FilterRows::new(&s.ws.tree, self.model.zoom, q.clone(), opts.hide_completed)
                        .with_expansion(opts.search_expanded.clone(), opts.keep_visible)
                        .with_sticky(sticky);
                    scan.advance(&s.ws.tree, usize::MAX);
                    scan.finish()
                }
                _ => flowie_core::flatten::flatten_outline(&s.ws.tree, self.model.zoom, opts.hide_completed, self.link_fold_override()),
            };
            s.ws.tree.add_virtuals(virtuals);
            rows
        });

        self.apply_rows(new_rows, animate, reset_list, cx);
    }

    /// Update `self.model.rows` incrementally for local structural edits when a search filter is active,
    /// avoiding a synchronous full-outline rescan on the UI thread while keeping newly created or
    /// edited bullets visible.
    /// `texts` are rows whose content changed (or that a fold in the results opened or
    /// closed), matched again with what is below them. `keep_edited` keeps rows the user just
    /// created or edited showing even when they don't match; edits from elsewhere don't.
    pub(super) fn try_incremental_search_refresh(&mut self, changes: &[Change], texts: &[NodeId], keep_edited: bool, cx: &mut App) -> bool {
        if changes.len() + texts.len() > 256 {
            return false;
        }
        let opts = self.view_options(cx);
        let Some(query) = opts.query else { return false };
        let hide_completed = opts.hide_completed;
        let refresh = self.model.search_rows_after(&self.session.read(cx).ws.tree, &query, hide_completed, changes, texts, keep_edited);

        match refresh {
            SearchRefresh::Rescan => false,
            SearchRefresh::Unchanged => true,
            SearchRefresh::Rows { highlight_terms, rows } => {
                self.model.highlight_terms = highlight_terms;
                self.apply_rows(rows, true, false, cx);
                true
            }
        }
    }

    /// Match `ids` (rows whose content changed, or that a fold in the results opened or
    /// closed) against the search again with what is below them, or read the results again.
    pub(super) fn refresh_search_rows(&mut self, ids: &[NodeId], animate: bool, cx: &mut gpui::Context<Self>) {
        if self.search_task.is_some() || !self.try_incremental_search_refresh(&[], ids, false, cx) {
            self.refilter(animate, cx);
        }
    }

    /// Read the page again: search results across idle slices on a large outline, keeping
    /// the list where it is, instead of one synchronous scan.
    pub(super) fn refilter(&mut self, animate: bool, cx: &mut gpui::Context<Self>) {
        if !self.model.query.is_empty() && self.session.read(cx).ws.tree.len() >= crate::outline::search_work::LARGE_OUTLINE {
            self.filter_rows_keeping(false, cx);
        } else {
            self.refresh(animate, cx);
        }
    }

    /// Incrementally splice `self.model.rows` and `self.model.display` for local structural or fold edits in
    /// unfiltered pages showing no mirror rows, avoiding O(N) `flatten_mapped` + `changed_ranges`.
    /// A mirror elsewhere in the outline (the tutorial has one) doesn't matter: only one that
    /// rows the edit brings in could show.
    pub(super) fn try_incremental_outline_refresh(&mut self, changes: &[Change], animate: bool, cx: &mut App) -> bool {
        if !self.model.query.is_empty()
            || self.link_fold_override().is_some()
            || self.search_task.is_some()
            || !self.model.virtual_rows.is_empty()
            || self.model.zoom.is_virtual()
            || self.model.rows_had_uncommitted_journal
        {
            return false;
        }
        if changes.is_empty() {
            return true;
        }
        if changes.len() > MAX_SPLICED_CHANGES {
            return false;
        }

        let plan_opt = {
            let s = self.session.read(cx);
            self.model.plan_outline_splice(&s.ws.tree, s.hide_completed, changes, animate)
        };

        let Some((plan, removed_ghosts)) = plan_opt else {
            return false;
        };
        for ghost in removed_ghosts {
            self.model.ghosts.insert(ghost.id, ghost);
        }

        match plan {
            RowPlan::NoOp => {
                let display = std::mem::take(&mut self.model.display);
                self.splice_height_estimates(&display, 0..0, 0..0, cx);
                self.model.display = display;
            }
            RowPlan::LocalSplice { row_removed, new_rows } => {
                self.apply_local_row_splice(row_removed, new_rows, animate, cx);
            }
            RowPlan::MultiStage { remove_spans, insertions } => {
                let rem_animate = animate && insertions.is_empty();
                let taken: NodeIdSet = remove_spans.iter().flat_map(|span| &self.model.rows[span.clone()]).map(|row| row.id).collect();
                for span in remove_spans.into_iter().rev() {
                    self.apply_local_row_splice(span, Vec::new(), rem_animate, cx);
                }
                // Subtrees that land before the same row (pasted or moved siblings) go in as
                // one splice, last first so the earlier positions stay put.
                let positions: Option<Vec<usize>> = {
                    let tree = &self.session.read(cx).ws.tree;
                    insertions.iter().map(|(chain, _)| find_insert_pos_excluding(&self.model.rows, &[], tree, chain)).collect()
                };
                let Some(positions) = positions.filter(|p| p.is_sorted()) else {
                    self.refresh(animate, cx);
                    return true;
                };
                let mut groups: Vec<(usize, Vec<Row>)> = Vec::new();
                for ((_, sub_rows), pos) in insertions.into_iter().zip(positions) {
                    match groups.last_mut() {
                        Some((at, rows)) if *at == pos => rows.extend(sub_rows),
                        _ => groups.push((pos, sub_rows)),
                    }
                }
                if groups.len() > MAX_SPLICES {
                    self.refresh(animate, cx);
                    return true;
                }
                for (pos, rows) in groups.into_iter().rev() {
                    // Rows that only moved far away are not new.
                    let animate = animate && !rows.iter().any(|row| taken.contains(&row.id));
                    self.apply_local_row_splice(pos..pos, rows, animate, cx);
                }
            }
        }
        // Only now: between two stages a moved row is on no page.
        self.model.drop_stale_block(&self.session.read(cx).ws.tree);
        true
    }

    fn apply_local_row_splice(&mut self, row_removed: Range<usize>, new_rows: Vec<Row>, animate: bool, cx: &App) {
        let old_display = std::mem::take(&mut self.model.display);
        let d_start = if row_removed.start == 0 { 0 } else { self.model.row_to_display_index(row_removed.start - 1) + 1 };
        let d_end =
            if row_removed.end < self.model.rows.len() { self.model.row_to_display_index(row_removed.end) } else { old_display.len() };
        let removed = d_start..d_end;
        let replacement = if animate && removed.len().max(new_rows.len()) <= MAX_ANIMATED_ROWS {
            self.animate_splice(&old_display[removed.clone()], &new_rows, cx)
        } else {
            new_rows.iter().map(|&row| DisplayRow { row, leaving: false }).collect()
        };
        self.model.rows.splice(row_removed, new_rows);
        self.model.rows_gen = self.model.rows_gen.wrapping_add(1);
        self.install_splice(old_display, removed, replacement, false, cx);
    }

    pub(super) fn apply_rows(&mut self, new_rows: Vec<Row>, animate: bool, reset_list: bool, cx: &App) {
        // Unchanged rows on either side need no animation or hash table updates.
        let old_display = std::mem::take(&mut self.model.display);
        let (removed, inserted) = changed_ranges(&old_display, &new_rows, |a, b| !a.leaving && a.row == *b);
        let middle = &new_rows[inserted.clone()];
        let replacement = if animate && !prefers_reduced_motion(cx) && removed.len().max(inserted.len()) <= MAX_ANIMATED_ROWS {
            self.animate_splice(&old_display[removed.clone()], middle, cx)
        } else {
            middle.iter().map(|&row| DisplayRow { row, leaving: false }).collect()
        };
        self.model.rows = new_rows;
        self.model.rows_gen = self.model.rows_gen.wrapping_add(1);
        self.model.rows_had_uncommitted_journal = !self.session.read(cx).ws.tree.journal().is_empty();
        self.install_splice(old_display, removed, replacement, reset_list, cx);
        self.model.drop_stale_block(&self.session.read(cx).ws.tree);
    }

    fn animate_splice(&mut self, old: &[DisplayRow], new: &[Row], cx: &App) -> Vec<DisplayRow> {
        let tree = &self.session.read(cx).ws.tree;
        let can_render = |id| tree.contains(id) || self.model.ghosts.contains_key(&tree.resolve(id));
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
        display: Vec<DisplayRow>,
        removed: Range<usize>,
        replacement: Vec<DisplayRow>,
        reset_list: bool,
        cx: &App,
    ) {
        let new_len = display.len() - removed.len() + replacement.len();
        let changed = !removed.is_empty() || !replacement.is_empty();
        let anchor = if changed && !reset_list { self.splice_anchor(&display, &removed, &replacement, new_len) } else { None };
        let splice = self.model.splice_display(display, removed, replacement);
        // Drop leave tweens for rows a reset or a bulk edit removes before their animation ends.
        for &id in &splice.dropped_leaving {
            self.anims.clear_leave(id);
        }
        let (removed, inserted, old_len) = (splice.removed, splice.inserted, splice.old_len);
        let skip_reset = reset_list && !changed && self.list.item_count() == old_len + HEAD + 1;
        if skip_reset {
            self.list.scroll_to(gpui::ListOffset::default());
        } else if reset_list || self.list.item_count() != old_len + HEAD + 1 || inserted.len() > BULK_ROWS {
            self.list.reset_with_uniform_height(new_len + HEAD + 1, self.row_height_hint(&self.model.display, cx));
        } else if changed {
            self.list.splice(removed.start + HEAD..removed.end + HEAD, inserted.len());
        }
        if let Some(anchor) = anchor {
            self.list.scroll_to(anchor);
        }
        if reset_list && !skip_reset {
            self.heights.invalidate();
        } else {
            let display = std::mem::take(&mut self.model.display);
            self.splice_height_estimates(&display, removed, inserted, cx);
            self.model.display = display;
        }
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
        let column = self.column_layout_for(list_w, cx).column;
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
            let text_w = row_text_width(column, d.row.depth, src.kind, &theme.content);
            let per_line = (text_w / (font_size * 0.5)).max(20.);
            let lines = (src.text.chars().count() as f32 / per_line).ceil().max(1.);
            let note = if src.note.is_empty() { 0.0 } else { note_line_h };
            let image = self
                .row_image(d.row.id, cx)
                .map_or(0.0, |(_, info)| flowie_ui::image::image_box(super::images::image_dimensions(info)).1 + 6.0);
            total += line_h * lines + top_pad + bottom_pad + note + image;
            count += 1;
        }
        px(if count == 0 { base_row } else { total / count as f32 })
    }

    pub fn tick(&mut self, cx: &App) {
        if self.model.leaving_indices.iter().any(|&ix| self.anims.is_leaving_done(self.model.display[ix].row.id)) {
            let first = self.model.leaving_indices[0];
            let last = self.model.leaving_indices.last().copied().unwrap();
            if last - first <= 256 {
                let display = std::mem::take(&mut self.model.display);
                let range = first..last + 1;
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
                            self.model.ghosts.remove(&real);
                        }
                        false
                    })
                    .collect();
                self.install_splice(display, range, new, false, cx);
            } else {
                // Distant leaving rows (e.g. consecutive deletes in different regions): remove
                // finished runs from right to left so each splice stays O(1) without spanning the gap.
                let mut finished_runs: Vec<Range<usize>> = Vec::new();
                for &ix in &self.model.leaving_indices {
                    if self.anims.is_leaving_done(self.model.display[ix].row.id) {
                        if let Some(last_run) = finished_runs.last_mut() {
                            if ix == last_run.end {
                                last_run.end = ix + 1;
                                continue;
                            }
                        }
                        finished_runs.push(ix..ix + 1);
                    }
                }
                for run in finished_runs.into_iter().rev() {
                    let display = std::mem::take(&mut self.model.display);
                    {
                        let tree = &self.session.read(cx).ws.tree;
                        for d in &display[run.clone()] {
                            self.anims.clear_leave(d.row.id);
                            let real = tree.resolve(d.row.id);
                            if !tree.contains(real) {
                                self.model.ghosts.remove(&real);
                            }
                        }
                    }
                    self.install_splice(display, run, Vec::new(), false, cx);
                }
            }
        }
        self.anims.gc();
        if !self.model.ghosts.is_empty() && self.model.leaving_indices.is_empty() {
            self.model.ghosts.clear();
        }
        if self.zoom_tween.is_some_and(|t| t.done() || prefers_reduced_motion(cx)) {
            self.zoom_tween = None;
        }
        if self.search_tween.is_some_and(|(t, _)| t.done() || prefers_reduced_motion(cx)) {
            self.search_tween = None;
        }
    }

    pub fn is_animating(&self) -> bool {
        self.anims.any_running()
            || self.zoom_tween.is_some()
            || self.search_tween.is_some()
            || !self.model.leaving_indices.is_empty()
            || self.wheel.running()
            || self.follow_edit > 0
            || self.follow_row.is_some()
            || self.selection_toolbar.is_animating()
    }

    /// Snap all active node-page animations (row tweens, zoom, search, wheel,
    /// popovers, capsule, and inline completion) to their settled end state.
    pub fn settle_motion(&mut self, cx: &mut gpui::Context<Self>) {
        self.anims.clear();
        self.zoom_tween = None;
        self.search_tween = None;
        self.wheel.stop();
        self.scroll_active = false;
        self.scroll_idle_deadline = None;
        self.scroll_idle_task = None;
        self.follow_edit = 0;
        self.follow_row = None;
        self.popover.settle_motion();
        if let Some(panel) = self.capsule_panel.as_mut() {
            panel.entrance.finish();
        }
        if let Some(bar) = self.math_bar.as_mut() {
            bar.entrance.finish();
        }
        if let Some(menu) = self.math_menu.as_mut() {
            menu.entrance.finish();
        }
        self.selection_toolbar.settle_motion();
        self.inline_cache.borrow_mut().entrance.finish();
        if !self.model.leaving_indices.is_empty() {
            self.refresh(false, cx);
        }
        cx.notify();
    }

    pub(super) fn sync_scroll_top_row(&self) {
        self.model.display_pos.set_scroll_top_row(self.list.logical_scroll_top().item_ix.saturating_sub(HEAD));
    }

    pub(super) fn list_item(&self, id: NodeId) -> Option<usize> {
        if id == self.model.zoom && id != ROOT {
            return Some(0);
        }
        self.model.display_index(id).map(|ix| ix + HEAD)
    }

    /// Rendered window-space content-column bounds of `id`'s row when currently visible in the virtual list.
    pub fn row_bounds(&self, id: NodeId, cx: &App) -> Option<gpui::Bounds<gpui::Pixels>> {
        let ix = self.list_item(id)?;
        let slot = self.list.bounds_for_item(ix)?;
        let col = self.column_layout_for(f32::from(slot.size.width), cx);
        let top_gap = ix
            .checked_sub(HEAD)
            .and_then(|d_ix| self.model.display.get(d_ix))
            .and_then(|d| {
                let s = self.session.read(cx);
                s.ws.tree.get(d.row.id).map(|_| {
                    let kind = s.ws.tree.content(d.row.id).kind;
                    crate::page::section_gap(kind, &cx.theme().content)
                })
            })
            .unwrap_or(0.0);
        Some(col.clamp_row_bounds(slot, top_gap))
    }

    pub fn row_on_screen(&self, id: NodeId) -> bool {
        let Some(ix) = self.list_item(id) else { return false };
        let view = self.list.viewport_bounds();
        self.list.bounds_for_item(ix).is_some_and(|b| b.top() < view.bottom() && b.bottom() > view.top())
    }

    fn reveal_list_item(&self, ix: usize) {
        let before = self.list.logical_scroll_top();
        self.list.scroll_to_reveal_item(ix);
        if ix > before.item_ix {
            let after = self.list.logical_scroll_top();
            if after.item_ix < before.item_ix || (after.item_ix == before.item_ix && after.offset_in_item < before.offset_in_item) {
                self.list.scroll_to(before);
            }
        }
        self.sync_scroll_top_row();
    }

    pub(crate) fn reveal(&self, id: NodeId) {
        if let Some(ix) = self.list_item(id) {
            self.reveal_list_item(ix);
        }
    }

    pub(crate) fn reveal_in(&self, id: NodeId, cx: &App) {
        let ix = {
            let tree = &self.session.read(cx).ws.tree;
            self.list_item_in(id, tree)
        };
        if let Some(ix) = ix {
            self.reveal_list_item(ix);
        }
    }

    /// Brings a row the page didn't put there itself (an agent's edit) into view. The list
    /// counts rows it hasn't drawn as next to no height, so revealing one far below the drawn
    /// rows lands short of it; the height map knows every row, but only after the next frame
    /// has synced it with the rows. So the reveal is retried by the map for a few frames.
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub fn reveal_followed(&mut self, id: NodeId) {
        self.follow_edit = 0;
        self.heights.note_scroll();
        self.reveal(id);
        self.follow_row = Some((id, 8));
    }

    pub fn follow_row_frame(&mut self) {
        let Some((id, left)) = self.follow_row else { return };
        let Some(ix) = self.list_item(id) else {
            self.follow_row = None;
            return;
        };
        if self.row_fully_on_screen(id) {
            self.follow_row = None;
            return;
        }
        if !self.reveal_list_item_by_map(ix) {
            self.reveal_list_item(ix);
        }
        self.follow_row = (left > 1).then_some((id, left - 1));
    }

    /// Scrolls the least that shows item `ix` by the height map; false while the map is out
    /// of date (it's synced at the start of each frame).
    fn reveal_list_item_by_map(&self, ix: usize) -> bool {
        let Some(top) = self.heights.scroll_top(&self.list, self.model.zoom) else { return false };
        let Some((row_top, row_h)) = self.heights.item_span(ix) else { return false };
        let reserve = if self.math_bar.is_some() { 92. } else { 0. };
        let view = (super::heights::Heights::viewport_height(&self.list) - reserve).max(40.);
        if view <= 0. {
            return false;
        }
        let goal = if row_top < top || row_h >= view {
            row_top
        } else if row_top + row_h > top + view {
            row_top + row_h - view
        } else {
            return true;
        };
        let moved = self.heights.scroll_to_px(&self.list, goal);
        self.sync_scroll_top_row();
        moved
    }

    pub fn reveal_edit(&self) {
        let Some(id) = self.editing_node() else { return };
        if self.row_fully_on_screen(id) {
            return;
        }
        // The list's own reveal knows nothing of the room the formula bar takes below the row.
        if self.math_bar.is_some() && self.list_item(id).is_some_and(|ix| self.reveal_list_item_by_map(ix)) {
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
        let reserve = if self.math_bar.is_some() { px(92.) } else { px(0.) };
        let safe_bottom = (view.bottom() - reserve).max(view.top() + px(40.));
        self.list
            .bounds_for_item(ix)
            .is_some_and(|b| (b.top() >= view.top() && b.bottom() <= safe_bottom) || (b.top() <= view.top() && b.bottom() >= safe_bottom))
    }
}
