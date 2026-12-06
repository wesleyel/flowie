//! Flattened display rows, list diffing/splicing, row animations, and reveal/follow.

use std::collections::HashSet;
use std::ops::Range;

use flowie_core::{merge_leaving, DisplayRow, NodeId, Row, ROOT};
use gpui::{px, App};

use crate::pages::{row_metrics_with, INDENT, PAD_X};
use crate::ui::anim::{self, Channel};
use crate::ui::theme::ActiveTheme;

use super::{NodePage, HEAD};

const MAX_ANIMATED_ROWS: usize = 150;
const BULK_ROWS: usize = 200;
const HINT_SAMPLE: usize = 64;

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
            reset_list = true;
        }
        let opts = self.view_options(cx);
        self.highlight_terms = opts.query.as_ref().map(|q| q.highlight_terms()).unwrap_or_default();
        let new_rows = self.session.update(cx, |s, _| {
            let (rows, virtuals) = flowie_core::flatten_mapped(&s.ws.tree, self.zoom, &opts);
            s.ws.tree.add_virtuals(virtuals);
            rows
        });

        self.apply_rows(new_rows, animate, reset_list, cx);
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
    }

    fn animate_splice(&mut self, old: &[DisplayRow], new: &[Row], cx: &App) -> Vec<DisplayRow> {
        let tree = &self.session.read(cx).ws.tree;
        let can_render = |id| tree.contains(id) || self.ghosts.contains_key(&tree.resolve(id));
        let previous: Vec<Row> =
            old.iter().filter(|d| (!d.leaving || !self.anims.is_leaving_done(d.row.id)) && can_render(d.row.id)).map(|d| d.row).collect();
        let old_ids: HashSet<NodeId> = old.iter().filter(|d| !d.leaving).map(|d| d.row.id).collect();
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
        let rebuild_index = removed.len() > display.len() / 2;
        if rebuild_index {
            self.display_pos.clear();
        } else {
            for d in &display[removed.clone()] {
                self.display_pos.remove(&d.row.id);
            }
        }
        self.display_pos.reserve(new_len.saturating_sub(self.display_pos.len()));
        // The suffix keeps its indices for edits of equal length (e.g. a move or a depth change).
        if rebuild_index {
            self.display_pos.extend(display[..removed.start].iter().enumerate().map(|(i, d)| (d.row.id, i)));
        }
        self.display_pos.extend(replacement.iter().zip(inserted.clone()).map(|(d, i)| (d.row.id, i)));
        if rebuild_index || removed.len() != inserted.len() {
            self.display_pos.extend(display[removed.end..].iter().zip(inserted.end..).map(|(d, i)| (d.row.id, i)));
        }
        // A live row never shares its display ID with another row. Real mirrors have their own
        // ID and each projected child is keyed by its occurrence. Only track exceptional rows.
        // Drop leave tweens for rows a reset or a bulk edit removes before their animation ends.
        for &ix in &self.leaving_indices {
            let id = display[ix].row.id;
            if self.display_pos.get(&id).is_none_or(|i| !inserted.contains(i) || !replacement[*i - inserted.start].leaving) {
                self.anims.clear_leave(id);
            }
        }
        self.virtual_rows.retain(|id| self.display_pos.get(id).is_some_and(|i| !inserted.contains(i)));
        self.virtual_rows.extend(replacement.iter().filter(|d| !d.leaving && d.row.id.is_virtual()).map(|d| d.row.id));
        // changed_ranges only retains live rows in the prefix and suffix. tick can remove
        // several finished leave animations while retaining unfinished ones inside its splice.
        self.leaving_indices = replacement.iter().zip(inserted.clone()).filter(|(d, _)| d.leaving).map(|(_, i)| i).collect();
        let changed = !removed.is_empty() || !inserted.is_empty();
        let anchor = if changed && !reset_list { self.splice_anchor(&display, new_len) } else { None };
        let old_len = display.len();
        display.splice(removed.clone(), replacement);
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
    }

    fn splice_anchor(&self, old: &[DisplayRow], new_len: usize) -> Option<gpui::ListOffset> {
        let scroll_top = self.list.logical_scroll_top();
        let top = scroll_top.item_ix.checked_sub(HEAD)?;
        if let Some(ix) = old.get(top).and_then(|d| self.display_pos.get(&d.row.id)) {
            return Some(gpui::ListOffset { item_ix: ix + HEAD, offset_in_item: scroll_top.offset_in_item });
        }
        if top == old.len() {
            return Some(gpui::ListOffset { item_ix: new_len + HEAD, offset_in_item: scroll_top.offset_in_item });
        }
        let mut depth = old.get(top)?.row.depth;
        let ancestor = old[..top].iter().rev().find_map(|d| {
            if d.row.depth >= depth {
                return None;
            }
            depth = d.row.depth;
            self.display_pos.get(&d.row.id)
        });
        let neighbor = || old[top..].iter().chain(old[..top].iter().rev()).find_map(|d| self.display_pos.get(&d.row.id));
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
            if let Some(h) = self.heights.cached_height(d.row.id, d.row.depth) {
                total += h;
                count += 1;
                continue;
            }
            let Some(node) = tree.get(d.row.id) else { continue };
            let src = tree.node(tree.source(d.row.id));
            let (font_size, line_h, top_pad) = row_metrics_with(node.kind, spacing, &theme.content);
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

    pub fn display_index(&self, id: NodeId) -> Option<usize> {
        self.display_pos.get(&id).copied().filter(|&ix| !self.display[ix].leaving)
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
            self.list.scroll_to_reveal_item(ix);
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
        self.list.bounds_for_item(ix).is_some_and(|b| b.top() >= view.top() && b.bottom() <= view.bottom())
    }
}
