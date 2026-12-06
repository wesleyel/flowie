//! The outline's height map for virtualized list scrolling and scrollbar accuracy.

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use flowie_core::{markup, BlockKind, NodeId, Tree, ROOT};
use flowie_editor::heights::{wrap_lines, HeightMap, RowKey, ScrollTarget};
use gpui::{px, App, ListOffset, ListState, Pixels, Window};

use crate::config::LineSpacing;
use crate::pages::{row_metrics_with, INDENT, PAD_X};
use crate::ui::anim::Channel;
use crate::ui::theme::ActiveTheme;

use super::{NodePage, HEAD};

const MIN_TEXT_WIDTH: f32 = 16.;

fn row_text_width(column: f32, depth: u16, kind: BlockKind) -> f32 {
    let extra = match kind {
        BlockKind::Quote => 12.,
        BlockKind::Code => 16.,
        _ => 0.,
    };
    (column - 2. * PAD_X - depth as f32 * INDENT - 24. - extra).max(MIN_TEXT_WIDTH)
}

struct Cached {
    key: RowKey,
    predicted: f64,
    measured: Option<f64>,
}

fn scroll_px(map: &HeightMap, list: &ListState) -> f64 {
    let top = list.logical_scroll_top();
    map.scroll_px(top.item_ix, f32::from(top.offset_in_item))
}

fn max_scroll(map: &HeightMap, list: &ListState) -> f64 {
    map.max_scroll(f64::from(list.viewport_bounds().size.height))
}

fn scroll_list_to(map: &HeightMap, list: &ListState, top_px: f64) {
    match map.scroll_target(f64::from(list.viewport_bounds().size.height), top_px) {
        ScrollTarget::End => list.scroll_to_end(),
        ScrollTarget::At { item_ix, into } => list.scroll_to(ListOffset { item_ix, offset_in_item: px(into) }),
    }
}

/// Apply a real pixel delta to the current logical anchor. No absolute coordinate survives
/// a frame: layout, a scrollbar jump or remeasurement can change the anchor. Returns false
/// when movement should stop in this direction.
pub(super) fn scroll_by(map: &HeightMap, list: &ListState, delta: Pixels) -> bool {
    if map.is_frozen() || list.viewport_bounds().size.height <= Pixels::ZERO {
        return false;
    }
    let max = max_scroll(map, list);
    // scroll_to_end() uses a past-the-last-item sentinel until layout resolves it.
    let target = scroll_px(map, list).min(max) + f64::from(delta);
    scroll_list_to(map, list, target);
    target > 0. && target < max
}

#[derive(Default)]
pub struct Heights {
    map: Rc<RefCell<HeightMap>>,
    pub(super) dirty: bool,
    /// Source nodes whose own text, note or image changed since the last prepaint. Cheaper than
    /// `dirty`: only the display rows showing them are recomputed.
    dirty_sources: Vec<NodeId>,
    rows: HashMap<NodeId, Cached>,
    zoom: Option<(NodeId, bool)>,
    edges: (Option<f64>, Option<f64>),
    glyphs: HashMap<(char, u32, bool, &'static str), f32>,
    column: f32,
    line_spacing: LineSpacing,
}

impl Heights {
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Mark one source node's content as changed (typing). Display rows showing it are
    /// re-predicted on the next prepaint; every other row keeps its cached height.
    pub fn invalidate_row(&mut self, src: NodeId) {
        if !self.dirty && !self.dirty_sources.contains(&src) {
            self.dirty_sources.push(src);
        }
    }

    fn sync_zoom(&mut self, zoom: NodeId, empty_hint: bool) -> bool {
        if self.zoom == Some((zoom, empty_hint)) {
            return false;
        }
        self.zoom = Some((zoom, empty_hint));
        self.edges = (None, None);
        self.dirty = true;
        true
    }

    fn header_height(&self, zoom: NodeId, empty_hint: bool) -> f64 {
        let measured = if self.zoom == Some((zoom, empty_hint)) { self.edges.0 } else { None };
        measured.unwrap_or(if zoom == ROOT && !empty_hint { 0. } else { 64. })
    }

    fn prune(&mut self, tree: &Tree, display_pos: &HashMap<NodeId, usize>) {
        let limit = tree.len().saturating_add(display_pos.len()).saturating_add(256);
        if self.rows.len() > limit {
            self.rows.retain(|id, _| if id.is_virtual() { display_pos.contains_key(id) } else { tree.contains(*id) });
        }
    }

    pub(super) fn cached_height(&self, id: NodeId, depth: u16) -> Option<f32> {
        self.rows.get(&id).filter(|c| c.key.depth == depth).map(|c| c.measured.unwrap_or(c.predicted) as f32)
    }

    pub(super) fn current_map(&self, zoom: NodeId) -> Option<Ref<'_, HeightMap>> {
        if self.dirty || self.zoom.is_none_or(|(z, _)| z != zoom) {
            return None;
        }
        let map = self.map.borrow();
        (!map.sums.is_empty()).then_some(map)
    }

    pub(super) fn scroll_top(&self, list: &ListState, zoom: NodeId) -> Option<f32> {
        self.current_map(zoom).map(|map| scroll_px(&map, list) as f32)
    }

    pub(super) fn viewport_height(list: &ListState) -> f32 {
        f32::from(list.viewport_bounds().size.height).max(0.)
    }

    pub(super) fn page_step(list: &ListState, overlap: f32) -> f32 {
        let view = Self::viewport_height(list);
        if view <= 0. {
            return 0.;
        }
        (view - overlap).max(overlap).max(40.)
    }

    pub(super) fn item_span(&self, item_ix: usize) -> Option<(f32, f32)> {
        let map = self.map.borrow();
        (item_ix < map.sums.len()).then(|| (map.sums.prefix(item_ix) as f32, map.sums.get(item_ix) as f32))
    }

    pub(super) fn item_at_px(&self, y_px: f32) -> Option<usize> {
        let map = self.map.borrow();
        (!map.sums.is_empty()).then(|| map.sums.find(f64::from(y_px.max(0.))).0)
    }

    pub(super) fn scroll_to_px(&self, list: &ListState, top_px: f32) -> bool {
        let map = self.map.borrow();
        if map.sums.is_empty() {
            return false;
        }
        scroll_list_to(&map, list, f64::from(top_px));
        true
    }

    pub fn scroll_model(&self, list: &ListState) -> Rc<dyn crate::ui::scrollbar::ScrollModel> {
        Rc::new(MappedScroll { list: list.clone(), map: self.map.clone() })
    }
}

struct MappedScroll {
    list: ListState,
    map: Rc<RefCell<HeightMap>>,
}

impl crate::ui::scrollbar::ScrollModel for MappedScroll {
    fn top(&self) -> f64 {
        scroll_px(&self.map.borrow(), &self.list)
    }

    fn max(&self) -> f64 {
        max_scroll(&self.map.borrow(), &self.list)
    }

    fn set_top(&self, top: f64) {
        scroll_list_to(&self.map.borrow(), &self.list, top);
    }

    fn drag(&self, on: bool) {
        self.map.borrow_mut().freeze(on);
    }
}

impl NodePage {
    pub(super) fn update_heights(&mut self, window: &Window, cx: &App) {
        let list_w = f32::from(self.list.viewport_bounds().size.width);
        self.sync_heights(list_w, window, cx);
    }

    pub(super) fn sync_heights(&mut self, list_w: f32, window: &Window, cx: &App) {
        if list_w <= 0. {
            return;
        }
        let (max_width, line_spacing) = {
            let cfg = self.config.read(cx).config();
            (cfg.content_width.max_px(), cfg.line_spacing)
        };
        let column = max_width.map_or(list_w, |max| list_w.min(max));
        let has_header = (self.rows.is_empty() && !self.query.is_empty()) || (self.zoom == ROOT && self.root_title.is_some());
        let mut stale_bounds = self.heights.sync_zoom(self.zoom, has_header);
        if (column - self.heights.column).abs() >= 1. || self.heights.line_spacing != line_spacing {
            self.heights.column = column;
            self.heights.line_spacing = line_spacing;
            self.heights.rows.clear();
            self.heights.edges = (None, None);
            self.heights.dirty = true;
            stale_bounds = true;
        }
        if self.heights.dirty {
            self.heights.dirty = false;
            {
                let tree = &self.session.read(cx).ws.tree;
                self.heights.prune(tree, &self.display_pos);
            }
            let mut values = Vec::with_capacity(self.display.len() + HEAD + 1);
            values.push(self.heights.header_height(self.zoom, has_header));
            for ix in 0..self.display.len() {
                values.push(self.row_height(ix, line_spacing, window, cx));
            }
            values.push(self.heights.edges.1.unwrap_or(40.));
            self.heights.dirty_sources.clear();
            self.heights.map.borrow_mut().reset(values);
        } else if !self.heights.dirty_sources.is_empty() {
            self.refresh_dirty_rows(line_spacing, window, cx);
        }
        if !stale_bounds {
            self.measure_drawn_items(cx);
        }
    }

    /// Recompute only the display rows whose source node was edited, updating the height map in
    /// place so unrelated rows and the scroll position are untouched.
    fn refresh_dirty_rows(&mut self, spacing: LineSpacing, window: &Window, cx: &App) {
        let sources = std::mem::take(&mut self.heights.dirty_sources);
        let hits: Vec<usize> = {
            let tree = &self.session.read(cx).ws.tree;
            (0..self.display.len())
                .filter(|&ix| {
                    let id = self.display[ix].row.id;
                    sources.contains(&id) || (tree.contains(id) && sources.contains(&tree.source(id)))
                })
                .collect()
        };
        for ix in hits {
            let h = self.row_height(ix, spacing, window, cx);
            self.heights.map.borrow_mut().set(ix + HEAD, h);
        }
    }

    fn measure_drawn_items(&mut self, cx: &App) {
        let count = self.display.len() + HEAD + 1;
        let mut ix = self.list.logical_scroll_top().item_ix;
        while ix < count {
            let Some(bounds) = self.list.bounds_for_item(ix) else { break };
            let h = f64::from(f32::from(bounds.size.height));
            if ix == 0 {
                self.heights.edges.0 = Some(h);
            } else if ix == count - 1 {
                self.heights.edges.1 = Some(h);
            } else {
                let d = self.display[ix - HEAD];
                let moving = d.leaving || self.anims.t(d.row.id, Channel::Enter).is_some_and(|t| t < 1.);
                if moving {
                    ix += 1;
                    continue;
                }
                let changed = self.heights.rows.get(&d.row.id).is_some_and(|c| c.measured.is_none_or(|prev| (prev - h).abs() >= 0.5));
                if changed {
                    let key = self.row_key(d.row.id, d.row.depth, cx).map(|(k, _)| k);
                    if let Some(cached) = self.heights.rows.get_mut(&d.row.id) {
                        cached.key = key.unwrap_or(cached.key);
                        cached.measured = Some(h);
                    }
                }
            }
            self.heights.map.borrow_mut().set(ix, h);
            ix += 1;
        }
    }

    fn row_key(&self, id: NodeId, depth: u16, cx: &App) -> Option<(RowKey, Option<(f32, f32)>)> {
        let s = self.session.read(cx);
        let tree = &s.ws.tree;
        let node = tree.get(id)?;
        let src = tree.node(tree.source(id));
        let image_box = self.row_image(id, cx).map(|(_, info)| crate::image::image_box(info));
        let key = RowKey::new(&src.text, &src.note, &src.image, image_box, node.kind, depth, self.heights.column);
        Some((key, image_box))
    }

    fn row_height(&mut self, ix: usize, spacing: LineSpacing, window: &Window, cx: &App) -> f64 {
        let d = self.display[ix];
        if d.leaving {
            return 0.;
        }
        let Some((key, image_box)) = self.row_key(d.row.id, d.row.depth, cx) else { return 0. };
        if let Some(cached) = self.heights.rows.get(&d.row.id).filter(|c| c.key == key) {
            return cached.measured.unwrap_or(cached.predicted);
        }
        let predicted = self.predict_row_height(d.row.id, d.row.depth, image_box, spacing, window, cx);
        self.heights.rows.insert(d.row.id, Cached { key, predicted, measured: None });
        predicted
    }

    fn predict_row_height(
        &mut self,
        id: NodeId,
        depth: u16,
        image_box: Option<(f32, f32)>,
        spacing: LineSpacing,
        window: &Window,
        cx: &App,
    ) -> f64 {
        let (kind, text, note_text) = {
            let s = self.session.read(cx);
            let tree = &s.ws.tree;
            let kind = tree.node(id).kind;
            let src = tree.node(tree.source(id));
            let text = if kind == BlockKind::Code { src.text.clone() } else { markup::plain_text(&src.text) };
            let note = (!src.note.is_empty()).then(|| markup::plain_text(&src.note));
            (kind, text, note)
        };
        let theme = cx.theme();
        let (font_size, line_h, top_pad) = row_metrics_with(kind, spacing, &theme.content);
        let bottom_pad = 3.0 + spacing.extra_row_pad();
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);
        let code = kind == BlockKind::Code;
        let width = row_text_width(self.heights.column, depth, kind);
        let image = image_box.map_or(0., |(_, h)| h + 6.);
        let bold = matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3);
        let family = if code { theme.fonts.mono } else { theme.fonts.content };
        let lines = self.count_lines(&text, width, font_size, bold, family, window);
        let mut h = top_pad + bottom_pad + lines as f32 * line_h + image;
        if code {
            h += 8.;
        }
        if let Some(note) = note_text {
            h += self.count_lines(&note, width, theme.content.note.size, false, theme.fonts.content, window) as f32 * note_line_h;
        }
        f64::from(h)
    }

    fn count_lines(&mut self, text: &str, width: f32, size: f32, bold: bool, family: &'static str, window: &Window) -> usize {
        let mut font = window.text_style().font();
        if bold {
            font.weight = gpui::FontWeight::BOLD;
        }
        font.family = family.into();
        let system = window.text_system();
        let font_id = system.resolve_font(&font);
        let glyphs = &mut self.heights.glyphs;
        let size_key = (size * 4.).round() as u32;
        wrap_lines(text, width, |ch| {
            *glyphs
                .entry((ch, size_key, bold, family))
                .or_insert_with(|| system.advance(font_id, px(size), ch).map_or(size * 0.5, |advance| f32::from(advance.width)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_change_invalidates_cached_header_height() {
        let mut h = Heights::default();
        let page_a = NodeId::random();
        let page_b = NodeId::random();

        assert!(h.sync_zoom(page_a, false));
        assert_eq!(h.header_height(page_a, false), 64.);
        h.edges = (Some(88.), Some(260.));
        assert_eq!(h.header_height(page_a, false), 88.);
        assert!(!h.sync_zoom(page_a, false));
        assert_eq!(h.header_height(page_a, false), 88.);

        assert!(h.sync_zoom(ROOT, false));
        assert_eq!(h.edges, (None, None));
        assert!(h.dirty);
        assert_eq!(h.header_height(ROOT, false), 0.);

        h.edges.0 = Some(0.);
        assert!(h.sync_zoom(page_b, false));
        assert_eq!(h.edges, (None, None));
        assert_eq!(h.header_height(page_b, false), 64.);

        h.sync_zoom(ROOT, false);
        h.edges.0 = Some(0.);
        assert!(h.sync_zoom(ROOT, true));
        assert_eq!(h.edges, (None, None));
    }

    #[test]
    fn invalidate_row_queues_once_and_yields_to_full_invalidation() {
        let mut h = Heights::default();
        let (a, b) = (NodeId::random(), NodeId::random());
        h.invalidate_row(a);
        h.invalidate_row(a);
        h.invalidate_row(b);
        assert_eq!(h.dirty_sources, vec![a, b]);
        assert!(!h.dirty);
        h.invalidate();
        h.invalidate_row(NodeId::random());
        assert_eq!(h.dirty_sources.len(), 2, "a full rebuild is already pending");
    }

    #[test]
    fn prune_drops_deleted_and_stale_virtual_rows() {
        let mut tree = Tree::new();
        let live_a = tree.create_at(ROOT, 0, "a");
        let live_b = tree.create_at(ROOT, 1, "b");
        let deleted = tree.create_at(ROOT, 2, "gone");
        tree.delete(deleted);

        let v_live = flowie_core::tree::virtual_id(live_a, live_b);
        let v_stale = flowie_core::tree::virtual_id(live_b, live_a);
        let mut display_pos = HashMap::new();
        display_pos.insert(live_a, 0);
        display_pos.insert(live_b, 1);
        display_pos.insert(v_live, 2);

        let mut h = Heights::default();
        let dummy = || Cached { key: RowKey::new("", "", "", None, BlockKind::Bullet, 0, 600.), predicted: 30., measured: Some(30.) };
        for id in [live_a, live_b, deleted, v_live, v_stale] {
            h.rows.insert(id, dummy());
        }
        for _ in 0..300 {
            h.rows.insert(NodeId::random(), dummy());
        }

        h.prune(&tree, &display_pos);

        assert!(h.rows.contains_key(&live_a));
        assert!(h.rows.contains_key(&live_b));
        assert!(h.rows.contains_key(&v_live));
        assert!(!h.rows.contains_key(&deleted));
        assert!(!h.rows.contains_key(&v_stale));
        assert_eq!(h.rows.len(), 3);
    }

    #[test]
    fn deep_rows_keep_a_minimum_text_width() {
        let deep_w = row_text_width(300., 30, BlockKind::Bullet);
        assert!(deep_w >= MIN_TEXT_WIDTH);
        assert!(row_text_width(100., 0, BlockKind::Code) >= MIN_TEXT_WIDTH);
        assert!(wrap_lines("deeply nested paragraph text", deep_w, |_| 8.) > 1);
    }

    #[test]
    fn item_span_and_item_at_px_resolve_page_offsets() {
        let h = Heights::default();
        assert_eq!(h.item_span(0), None);
        assert_eq!(h.item_at_px(10.), None);

        h.map.borrow_mut().reset(vec![64., 30., 50., 20.]);
        assert_eq!(h.item_span(0), Some((0., 64.)));
        assert_eq!(h.item_span(2), Some((94., 50.)));
        assert_eq!(h.item_span(4), None);

        assert_eq!(h.item_at_px(-10.), Some(0));
        assert_eq!(h.item_at_px(64.), Some(1));
        assert_eq!(h.item_at_px(100.), Some(2));
        assert_eq!(h.item_at_px(999.), Some(3));
    }
}
