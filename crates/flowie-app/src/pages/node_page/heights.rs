//! The outline's height map for virtualized list scrolling and scrollbar accuracy.

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use flowie_core::{markup, BlockKind, DisplayRow, NodeId, Tree, ROOT};
use flowie_editor::heights::{wrap_lines, HeightMap, RowKey, ScrollTarget};
use gpui::{px, App, ListOffset, ListState, Pixels, Window};

use crate::config::LineSpacing;
use crate::pages::{row_metrics_with, INDENT, PAD_X};
use crate::platform::Instant;
use crate::ui::anim::Channel;
use crate::ui::theme::{ActiveTheme, ContentMetrics, Fonts};

use super::{NodePage, HEAD};

const MIN_TEXT_WIDTH: f32 = 16.;
// Regular outlines settle in one render. On large pages keep prediction out of the input path.
const EAGER_ROWS: usize = 256;
const REFINE_BUDGET: Duration = Duration::from_millis(2);
const MAX_ROWS_PER_FRAME: usize = 2048;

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
    /// Next off-screen row whose seed still needs validating against content and layout.
    refine_from: usize,
    /// Small newly inserted ranges take priority over the off-screen sweep.
    inserted: Range<usize>,
    revision: u64,
    /// The list's last paint may predate a splice, edit, or page/column change.
    bounds_stale: bool,
    zoom: Option<(NodeId, bool)>,
    edges: (Option<f64>, Option<f64>),
    glyphs: HashMap<(char, u32, bool, &'static str), f32>,
    column: f32,
    line_spacing: LineSpacing,
    typography: Option<(ContentMetrics, Fonts)>,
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
        let needs_measurement = self.sync_heights(list_w, window, cx);
        let refining = self.heights.refine_from < self.display.len() && !self.heights.map.borrow().is_frozen();
        if needs_measurement || refining {
            window.request_animation_frame();
        }
    }

    /// Returns true when the next paint will provide fresh viewport measurements.
    pub(super) fn sync_heights(&mut self, list_w: f32, window: &Window, cx: &App) -> bool {
        if list_w <= 0. {
            return self.heights.dirty;
        }
        let (max_width, line_spacing) = {
            let cfg = self.config.read(cx).config();
            (cfg.content_width.max_px(), cfg.line_spacing)
        };
        let column = max_width.map_or(list_w, |max| list_w.min(max));
        let has_header = (self.rows.is_empty() && !self.query.is_empty()) || (self.zoom == ROOT && self.root_title.is_some());
        self.heights.sync_zoom(self.zoom, has_header);
        let theme = cx.theme();
        let typography = Some((theme.content, theme.fonts));
        if (column - self.heights.column).abs() >= 1. || self.heights.line_spacing != line_spacing || self.heights.typography != typography
        {
            self.heights.column = column;
            self.heights.typography = typography;
            self.heights.line_spacing = line_spacing;
            self.heights.rows.clear();
            self.heights.edges = (None, None);
            self.heights.dirty = true;
        }
        if self.heights.dirty {
            self.heights.dirty = false;
            {
                let tree = &self.session.read(cx).ws.tree;
                self.heights.prune(tree, &self.display_pos);
            }
            let mut values = Vec::with_capacity(self.display.len() + HEAD + 1);
            values.push(self.heights.header_height(self.zoom, has_header));
            values.extend(self.seed_heights(&self.display, cx));
            values.push(self.heights.edges.1.unwrap_or(40.));
            self.heights.map.borrow_mut().reset(values);
            self.heights.refine_from = 0;
            self.heights.inserted = 0..0;
            self.heights.revision = self.session.read(cx).ws.tree.revision();
            self.heights.bounds_stale = true;
        }
        // Bounds available during render come from the previous paint. Only attribute them to
        // current row content once the list has had a chance to draw the new rows.
        let stale = std::mem::take(&mut self.heights.bounds_stale) || !self.heights.dirty_sources.is_empty();
        if !stale {
            self.measure_drawn_items(cx);
        }
        if !self.heights.dirty_sources.is_empty() {
            self.refresh_dirty_rows(line_spacing, window, cx);
        }
        self.refine_estimates(line_spacing, window, cx);
        stale
    }

    fn seed_heights<'a>(&'a self, rows: &'a [DisplayRow], cx: &App) -> impl Iterator<Item = f64> + 'a {
        let estimate = f64::from(self.row_height_hint(rows, cx));
        rows.iter().map(
            move |d| {
                if d.leaving {
                    0.
                } else {
                    self.heights.cached_height(d.row.id, d.row.depth).map(f64::from).unwrap_or(estimate)
                }
            },
        )
    }

    /// The prefix and suffix keep their current measurements when an edit changes row order.
    /// A refresh can also carry arbitrary content changes outside its splice (undo, sync, etc.).
    /// Revalidate those seeds in later frames when the tree revision has changed.
    pub(super) fn splice_height_estimates(&mut self, display: &[DisplayRow], removed: Range<usize>, inserted: Range<usize>, cx: &App) {
        if self.heights.dirty {
            return;
        }
        let revision = self.session.read(cx).ws.tree.revision();
        if revision != self.heights.revision {
            self.heights.refine_from = 0;
            self.heights.revision = revision;
            self.heights.bounds_stale = true;
        }
        if removed.is_empty() && inserted.is_empty() {
            return;
        }
        let estimates = self.seed_heights(&display[inserted.clone()], cx).collect();
        self.heights.map.borrow_mut().splice(removed.start + HEAD..removed.end + HEAD, estimates);
        self.heights.refine_from = self.heights.refine_from.min(inserted.start);
        self.heights.inserted = if inserted.len() <= EAGER_ROWS { inserted } else { 0..0 };
        self.heights.bounds_stale = true;
    }

    fn refine_estimates(&mut self, spacing: LineSpacing, window: &Window, cx: &App) {
        // Dragging uses a frozen map. Don't queue thousands of refinements for release.
        if self.heights.map.borrow().is_frozen() {
            return;
        }
        let start = Instant::now();
        let n = self.display.len();
        for step in 0..MAX_ROWS_PER_FRAME {
            let ix = if let Some(ix) = self.heights.inserted.next() {
                ix
            } else if self.heights.refine_from < n {
                let ix = self.heights.refine_from;
                self.heights.refine_from += 1;
                ix
            } else {
                break;
            };
            let height = self.row_height(ix, spacing, window, cx);
            self.heights.map.borrow_mut().set(ix + HEAD, height);
            if n > EAGER_ROWS && step % 16 == 15 && start.elapsed() >= REFINE_BUDGET {
                break;
            }
        }
    }

    /// Recompute only the display rows whose source node was edited, updating the height map in
    /// place so unrelated rows and the scroll position are untouched.
    fn refresh_dirty_rows(&mut self, spacing: LineSpacing, window: &Window, cx: &App) {
        let sources = std::mem::take(&mut self.heights.dirty_sources);
        let tree = &self.session.read(cx).ws.tree;
        let mut hits = Vec::new();
        for &src in &sources {
            hits.extend(self.display_index(src));
            hits.extend(tree.mirrors_of(src).into_iter().filter_map(|id| self.display_index(id)));
        }
        hits.extend(self.virtual_rows.iter().filter(|&&id| sources.contains(&tree.source(id))).filter_map(|&id| self.display_index(id)));
        for ix in hits {
            let h = self.row_height(ix, spacing, window, cx);
            self.heights.map.borrow_mut().set(ix + HEAD, h);
        }
    }

    fn measure_drawn_items(&mut self, cx: &App) {
        let count = self.display.len() + HEAD + 1;
        let mut ix = self.list.logical_scroll_top().item_ix;
        let bottom = self.list.viewport_bounds().bottom();
        while ix < count {
            let Some(bounds) = self.list.bounds_for_item(ix) else { break };
            if bounds.top() >= bottom {
                break;
            }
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
                let changed = self.heights.rows.get(&d.row.id).is_none_or(|c| c.measured.is_none_or(|prev| (prev - h).abs() >= 0.5));
                if changed {
                    if let Some((key, _)) = self.row_key(d.row.id, d.row.depth, cx) {
                        self.heights.rows.insert(d.row.id, Cached { key, predicted: h, measured: Some(h) });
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
        let image_box = if node.kind == BlockKind::Image && !src.image.is_empty() {
            self.row_image(id, cx).map(|(_, info)| crate::image::image_box(info))
        } else {
            None
        };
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
        let tree = &self.session.read(cx).ws.tree;
        let kind = tree.node(id).kind;
        let src = tree.node(tree.source(id));
        let text = if kind == BlockKind::Code { std::borrow::Cow::Borrowed(src.text.as_str()) } else { markup::plain_text_cow(&src.text) };
        let note_text = (!src.note.is_empty()).then(|| markup::plain_text_cow(&src.note));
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

    /// A cold page has a complete offset map immediately. Settling, folding and editing a
    /// mirrored row must all retain the association between a display occurrence and its height.
    #[gpui::test]
    fn provisional_heights_settle_and_follow_the_display_splice(cx: &mut gpui::TestAppContext) {
        use crate::config::{AppConfig, ConfigStore};
        use crate::services::session::DocumentSession;
        use flowie_doc::Workspace;
        use gpui::AppContext as _;

        let mut tree = Tree::new();
        let folder = tree.create_at(ROOT, 0, "folder");
        let child = tree.create_at(folder, 0, "child");
        let projected = flowie_core::tree::virtual_id(tree.create_mirror(folder, ROOT, 1).unwrap(), child);
        let mirror = tree.create_mirror(child, ROOT, 2).unwrap();
        for i in 0..MAX_ROWS_PER_FRAME {
            tree.create_at(ROOT, i + 3, "short");
        }
        let last = tree.create_at(ROOT, MAX_ROWS_PER_FRAME + 3, "last");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let page = cx.add_window(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        page.update(cx, |p, w, cx| {
            // Pin the starting state independent of any paint the test window performed.
            p.heights = Heights::default();
            p.sync_heights(600., w, cx);
            assert_eq!(p.heights.map.borrow().sums.len(), p.display.len() + HEAD + 1);
            assert!(p.heights.refine_from < p.display.len());
            assert!(p.heights.cached_height(last, 0).is_none());
            while p.heights.refine_from < p.display.len() {
                let before = p.heights.refine_from;
                p.sync_heights(600., w, cx);
                assert!(p.heights.refine_from > before);
            }
            let height = |p: &NodePage, id| p.heights.map.borrow().sums.get(p.display_index(id).unwrap() + HEAD);
            let short = height(p, last);
            assert_eq!(p.heights.cached_height(last, 0).map(f64::from), Some(short));
            let long = "wrapping word ".repeat(100);
            p.session.update(cx, |s, _| s.ws.tree.set_text(child, &long));
            p.heights.invalidate_row(child);
            p.sync_heights(600., w, cx);
            for id in [child, projected, mirror] {
                assert!(height(p, id) > short);
            }
            assert_eq!(height(p, last), short);

            p.list.scroll_to(ListOffset { item_ix: p.list_item(child).unwrap(), offset_in_item: px(5.) });
            p.session.update(cx, |s, _| s.ws.tree.set_collapsed(folder, true));
            p.refresh(true, cx);
            // Leave rows remain in the display for the shrink animation, but logical row indices
            // immediately match the flattened tree. Force its completion deterministically.
            assert_eq!(p.row_index(child), None);
            assert_eq!(p.row_index(mirror).map(|i| p.rows[i].id), Some(mirror));
            p.anims.clear();
            p.tick(cx);
            assert_eq!(p.list.logical_scroll_top().item_ix, p.list_item(folder).unwrap());
            assert_eq!(height(p, last), short);
            assert_eq!(p.heights.map.borrow().sums.len(), p.display.len() + HEAD + 1);
        })
        .unwrap();
    }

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
