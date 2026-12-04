//! Flattened display rows, list diffing/splicing, row animations, and reveal/follow.

use std::collections::{HashMap, HashSet};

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

/// Frames `follow_edit` keeps revealing the edited row while layout settles.
const FOLLOW_FRAMES: u8 = 8;

impl NodePage {
    pub fn refresh(&mut self, animate: bool, cx: &mut App) {
        self.refresh_with(animate, false, cx);
    }

    pub fn refresh_reset(&mut self, cx: &mut App) {
        self.refresh_with(false, true, cx);
    }

    fn refresh_with(&mut self, animate: bool, mut reset_list: bool, cx: &mut App) {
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

        let shown = self.display.iter().filter(|d| !d.leaving).count();
        let animate = animate && new_rows.len().abs_diff(shown) <= MAX_ANIMATED_ROWS;
        let old_display = std::mem::take(&mut self.display);
        let new_display: Vec<DisplayRow> = if animate {
            let s = self.session.read(cx);
            let old: Vec<Row> = old_display
                .iter()
                .filter(|d| !d.leaving || !self.anims.is_leaving_done(d.row.id))
                .filter(|d| s.ws.tree.contains(d.row.id) || self.ghosts.contains_key(&s.ws.tree.resolve(d.row.id)) || d.leaving)
                .map(|d| d.row)
                .collect();
            let old_ids: HashSet<NodeId> = old_display.iter().filter(|d| !d.leaving).map(|d| d.row.id).collect();
            let merged = merge_leaving(&old, &new_rows);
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
                .into_iter()
                .filter(|d| !d.leaving || s.ws.tree.contains(d.row.id) || self.ghosts.contains_key(&s.ws.tree.resolve(d.row.id)))
                .collect()
        } else {
            new_rows.iter().map(|&row| DisplayRow { row, leaving: false }).collect()
        };

        self.row_pos = new_rows.iter().enumerate().map(|(ix, r)| (r.id, ix)).collect();
        self.rows = new_rows;
        self.rows_gen = self.rows_gen.wrapping_add(1);
        self.set_display(&old_display, new_display, reset_list, cx);
    }

    fn set_display(&mut self, old: &[DisplayRow], new: Vec<DisplayRow>, reset_list: bool, cx: &App) {
        let mut pos = HashMap::with_capacity(new.len());
        for (ix, d) in new.iter().enumerate() {
            pos.entry(d.row.id)
                .and_modify(|v| {
                    if !d.leaving {
                        *v = ix;
                    }
                })
                .or_insert(ix);
        }
        self.display_pos = pos;
        if reset_list {
            self.list.reset_with_uniform_height(new.len() + HEAD + 1, self.row_height_hint(&new, cx));
        } else {
            self.splice_list(old, &new, cx);
        }
        self.display = new;
        self.heights.invalidate();
    }

    fn splice_list(&self, old: &[DisplayRow], new: &[DisplayRow], cx: &App) {
        let scroll_top = self.list.logical_scroll_top();
        let top = scroll_top.item_ix.checked_sub(HEAD);
        let anchor = top.and_then(|ix| old.get(ix)).map(|d| d.row.id);
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let suffix = old[prefix..].iter().rev().zip(new[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
        let old_end = old.len() - suffix;
        let new_count = new.len() - suffix - prefix;
        if self.list.item_count() != old.len() + HEAD + 1 {
            self.list.reset_with_uniform_height(new.len() + HEAD + 1, self.row_height_hint(new, cx));
            return;
        }
        if old_end == prefix && new_count == 0 {
            return;
        }
        if new_count > BULK_ROWS {
            self.list.reset_with_uniform_height(new.len() + HEAD + 1, self.row_height_hint(new, cx));
        } else {
            self.list.splice(prefix + HEAD..old_end + HEAD, new_count);
        }
        let Some(top) = top else { return };
        if let Some(ix) = anchor.and_then(|id| self.display_pos.get(&id).copied()) {
            self.list.scroll_to(gpui::ListOffset { item_ix: ix + HEAD, offset_in_item: scroll_top.offset_in_item });
        } else if !old.is_empty() && top == old.len() {
            self.list.scroll_to(gpui::ListOffset { item_ix: new.len() + HEAD, offset_in_item: scroll_top.offset_in_item });
        } else if let Some(row) = old.get(top) {
            let positions = &self.display_pos;
            let ancestor = old[..top].iter().rev().filter(|d| d.row.depth < row.row.depth).find_map(|d| positions.get(&d.row.id).copied());
            let neighbor = || old[top..].iter().chain(old[..top].iter().rev()).find_map(|d| positions.get(&d.row.id).copied());
            let item_ix = ancestor.or_else(neighbor).map_or(0, |ix| ix + HEAD);
            self.list.scroll_to(gpui::ListOffset { item_ix, offset_in_item: px(0.) });
        }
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
        if self.display.iter().any(|d| d.leaving && self.anims.is_leaving_done(d.row.id)) {
            let old = std::mem::take(&mut self.display);
            let ids: Vec<NodeId> = old.iter().filter(|d| d.leaving && self.anims.is_leaving_done(d.row.id)).map(|d| d.row.id).collect();
            let new: Vec<DisplayRow> = old.iter().copied().filter(|d| !(d.leaving && self.anims.is_leaving_done(d.row.id))).collect();
            {
                let s = self.session.read(cx);
                for id in ids {
                    self.anims.clear_leave(id);
                    let real = s.ws.tree.resolve(id);
                    if !s.ws.tree.contains(real) {
                        self.ghosts.remove(&real);
                    }
                }
            }
            self.set_display(&old, new, false, cx);
        }
        self.anims.gc();
        if !self.ghosts.is_empty() && !self.display.iter().any(|d| d.leaving) {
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
            || self.display.iter().any(|d| d.leaving)
            || self.wheel.running()
            || self.follow_edit > 0
    }

    pub fn row_index(&self, id: NodeId) -> Option<usize> {
        self.row_pos.get(&id).copied()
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
        self.follow_edit = FOLLOW_FRAMES;
        self.reveal_edit();
    }

    pub fn follow_edit_frame(&mut self) {
        if self.follow_edit == 0 {
            return;
        }
        self.reveal_edit();
        // Row bounds come from the previous layout: right after the viewport shrinks (the
        // software keyboard opening) they still say the row is visible.
        let settled = self.follow_edit <= FOLLOW_FRAMES - 2;
        let done = self
            .editing_node()
            .is_none_or(|id| settled && self.anims.t(id, Channel::Enter).is_none_or(|t| t >= 1.0) && self.row_fully_on_screen(id));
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
