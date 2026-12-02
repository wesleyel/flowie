//! The outline's height map for virtualized list scrolling and scrollbar accuracy.

use std::cell::RefCell;
use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use flowie_core::{markup, BlockKind, NodeId, Tree, ROOT};
use gpui::{px, App, ListOffset, ListState, Pixels, Window};

use crate::config::LineSpacing;
use crate::pages::{row_metrics_with, INDENT, NOTE_FONT_SIZE, NOTE_LINE_H, PAD_X};
use crate::platform;
use crate::ui::anim::Channel;

use super::{NodePage, HEAD};

#[derive(Default)]
pub struct Fenwick {
    tree: Vec<f64>,
    values: Vec<f64>,
}

impl Fenwick {
    pub fn new(values: Vec<f64>) -> Fenwick {
        let mut tree = values.clone();
        for i in 0..tree.len() {
            let j = i | (i + 1);
            if j < tree.len() {
                tree[j] += tree[i];
            }
        }
        Fenwick { tree, values }
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, i: usize) -> f64 {
        self.values.get(i).copied().unwrap_or(0.)
    }

    pub fn set(&mut self, i: usize, value: f64) {
        let Some(old) = self.values.get_mut(i) else { return };
        let delta = value - *old;
        *old = value;
        let mut j = i;
        while j < self.tree.len() {
            self.tree[j] += delta;
            j |= j + 1;
        }
    }

    pub fn prefix(&self, i: usize) -> f64 {
        let mut sum = 0.;
        let mut j = i.min(self.tree.len());
        while j > 0 {
            sum += self.tree[j - 1];
            j &= j - 1;
        }
        sum
    }

    pub fn total(&self) -> f64 {
        self.prefix(self.len())
    }

    pub fn find(&self, y: f64) -> (usize, f64) {
        if self.is_empty() {
            return (0, 0.);
        }
        let (mut i, mut rest) = (0usize, y.max(0.));
        let mut step = self.len().next_power_of_two();
        while step > 0 {
            let next = i + step;
            if next <= self.len() && self.tree[next - 1] <= rest {
                i = next;
                rest -= self.tree[next - 1];
            }
            step /= 2;
        }
        if i >= self.len() {
            (self.len() - 1, self.get(self.len() - 1))
        } else {
            (i, rest)
        }
    }
}

#[derive(Default)]
pub struct HeightMap {
    sums: Fenwick,
    frozen: bool,
    pending: Vec<(usize, f64)>,
}

impl HeightMap {
    fn reset(&mut self, values: Vec<f64>) {
        self.sums = Fenwick::new(values);
        self.pending.clear();
    }

    fn set(&mut self, i: usize, value: f64) {
        if (self.sums.get(i) - value).abs() < 0.5 {
            return;
        }
        if self.frozen {
            self.pending.push((i, value));
        } else {
            self.sums.set(i, value);
        }
    }

    fn freeze(&mut self, on: bool) {
        self.frozen = on;
        if !on {
            for (i, value) in std::mem::take(&mut self.pending) {
                self.sums.set(i, value);
            }
        }
    }

    fn scroll_px(&self, list: &ListState) -> f32 {
        let top = list.logical_scroll_top();
        (self.sums.prefix(top.item_ix) as f32 + f32::from(top.offset_in_item)).max(0.)
    }

    fn max_scroll(&self, list: &ListState) -> f32 {
        let view = f32::from(list.viewport_bounds().size.height);
        (self.sums.total() as f32 - view).max(0.)
    }

    fn scroll_to_px(&self, list: &ListState, top_px: f32) {
        let max = self.max_scroll(list);
        let top_px = top_px.clamp(0., max);
        if max > 0. && top_px >= max - 0.5 {
            list.scroll_to_end();
            return;
        }
        let (item_ix, into) = self.sums.find(f64::from(top_px));
        list.scroll_to(ListOffset { item_ix, offset_in_item: px(into as f32) });
    }
}

pub fn wrap_lines(text: &str, width: f32, mut advance: impl FnMut(char) -> f32) -> usize {
    let width = width.max(0.);
    let (mut lines, mut x) = (1usize, 0f32);
    let (mut word, mut word_w) = (Vec::new(), 0f32);
    let place = |word: &mut Vec<f32>, word_w: &mut f32, lines: &mut usize, x: &mut f32| {
        if word.is_empty() {
            return;
        }
        if *x > 0. && *x + *word_w > width {
            *lines += 1;
            *x = 0.;
        }
        if *word_w > width {
            for &w in word.iter() {
                if w > 0. && *x > 0. && *x + w > width {
                    *lines += 1;
                    *x = 0.;
                }
                *x += w;
            }
        } else {
            *x += *word_w;
        }
        word.clear();
        *word_w = 0.;
    };
    for ch in text.chars() {
        if ch == '\n' {
            place(&mut word, &mut word_w, &mut lines, &mut x);
            lines += 1;
            x = 0.;
            continue;
        }
        let w = advance(ch);
        if ch.is_whitespace() {
            place(&mut word, &mut word_w, &mut lines, &mut x);
            x += w;
        } else if is_cjk(ch) {
            place(&mut word, &mut word_w, &mut lines, &mut x);
            word.push(w);
            word_w = w;
            place(&mut word, &mut word_w, &mut lines, &mut x);
        } else {
            word.push(w);
            word_w += w;
        }
    }
    place(&mut word, &mut word_w, &mut lines, &mut x);
    lines
}

fn is_cjk(ch: char) -> bool {
    matches!(ch as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

const MIN_TEXT_WIDTH: f32 = 16.;

fn row_text_width(column: f32, depth: u16, kind: BlockKind) -> f32 {
    let extra = match kind {
        BlockKind::Quote => 12.,
        BlockKind::Code => 16.,
        _ => 0.,
    };
    (column - 2. * PAD_X - depth as f32 * INDENT - 24. - extra).max(MIN_TEXT_WIDTH)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RowKey {
    content: u64,
    image_box: Option<(u32, u32)>,
    kind: BlockKind,
    depth: u16,
    column: u32,
}

impl RowKey {
    fn new(text: &str, note: &str, image: &str, image_box: Option<(f32, f32)>, kind: BlockKind, depth: u16, column: f32) -> Self {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        note.hash(&mut h);
        image.hash(&mut h);
        Self { content: h.finish(), image_box: image_box.map(|(w, h)| (w.to_bits(), h.to_bits())), kind, depth, column: column.to_bits() }
    }
}

struct Cached {
    key: RowKey,
    predicted: f64,
    measured: Option<f64>,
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
    glyphs: HashMap<(char, u32, bool, bool), f32>,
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

    pub(super) fn scroll_top(&self, list: &ListState, zoom: NodeId) -> Option<f32> {
        if self.dirty || self.zoom.is_none_or(|(z, _)| z != zoom) {
            return None;
        }
        let map = self.map.borrow();
        if map.sums.is_empty() {
            return None;
        }
        Some(map.scroll_px(list))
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
        map.scroll_to_px(list, top_px);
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
    fn top(&self) -> Pixels {
        px(self.map.borrow().scroll_px(&self.list))
    }

    fn max(&self) -> Pixels {
        px(self.map.borrow().max_scroll(&self.list))
    }

    fn set_top(&self, top: Pixels) {
        self.map.borrow().scroll_to_px(&self.list, f32::from(top));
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
        let (font_size, line_h, top_pad) = row_metrics_with(kind, spacing);
        let bottom_pad = 3.0 + spacing.extra_row_pad();
        let note_line_h = spacing.scale_line_h(NOTE_LINE_H);
        let code = kind == BlockKind::Code;
        let width = row_text_width(self.heights.column, depth, kind);
        let image = image_box.map_or(0., |(_, h)| h + 6.);
        let bold = matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3);
        let lines = self.count_lines(&text, width, font_size, bold, code, window);
        let mut h = top_pad + bottom_pad + lines as f32 * line_h + image;
        if code {
            h += 8.;
        }
        if let Some(note) = note_text {
            h += self.count_lines(&note, width, NOTE_FONT_SIZE, false, false, window) as f32 * note_line_h;
        }
        f64::from(h)
    }

    fn count_lines(&mut self, text: &str, width: f32, size: f32, bold: bool, mono: bool, window: &Window) -> usize {
        let mut font = window.text_style().font();
        if bold {
            font.weight = gpui::FontWeight::BOLD;
        }
        if mono {
            font.family = platform::MONO_FONT.into();
        }
        let system = window.text_system();
        let font_id = system.resolve_font(&font);
        let glyphs = &mut self.heights.glyphs;
        let size_key = (size * 4.).round() as u32;
        wrap_lines(text, width, |ch| {
            *glyphs
                .entry((ch, size_key, bold, mono))
                .or_insert_with(|| system.advance(font_id, px(size), ch).map_or(size * 0.5, |advance| f32::from(advance.width)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fenwick_sums_finds_and_updates() {
        let mut f = Fenwick::new(vec![10., 20., 30., 40.]);
        assert_eq!((f.prefix(0), f.prefix(2), f.total()), (0., 30., 100.));
        assert_eq!(f.find(0.), (0, 0.));
        assert_eq!(f.find(35.), (2, 5.));
        assert_eq!(f.find(99.), (3, 39.));
        assert_eq!(f.find(500.), (3, 40.));
        f.set(1, 5.);
        assert_eq!((f.prefix(2), f.total()), (15., 85.));
        assert_eq!(f.find(16.), (2, 1.));
        let values: Vec<f64> = (0..1000).map(|i| (i % 7) as f64 * 3. + 1.).collect();
        let f = Fenwick::new(values.clone());
        for i in [0, 1, 17, 500, 999, 1000] {
            assert_eq!(f.prefix(i), values[..i].iter().sum::<f64>());
        }
        let (i, into) = f.find(values[..321].iter().sum::<f64>() + 0.5);
        assert_eq!((i, into), (321, 0.5));
    }

    #[test]
    fn wrapping_breaks_at_spaces_cjk_and_long_words() {
        let one = |_| 1.;
        assert_eq!(wrap_lines("", 10., one), 1);
        assert_eq!(wrap_lines("aaaa bbbb", 9., one), 1);
        assert_eq!(wrap_lines("aaaa bbbb", 8., one), 2);
        assert_eq!(wrap_lines("aaaa ", 4., one), 1);
        assert_eq!(wrap_lines("aaaaaaaaaa", 4., one), 3);
        assert_eq!(wrap_lines("一二三四五六七", 3., one), 3);
        assert_eq!(wrap_lines("a\nb", 10., one), 2);
    }

    #[test]
    fn frozen_map_holds_still_until_released() {
        let mut m = HeightMap::default();
        m.reset(vec![10., 10., 10.]);
        m.freeze(true);
        m.set(1, 50.);
        assert_eq!(m.sums.total(), 30.);
        m.freeze(false);
        assert_eq!(m.sums.total(), 70.);
    }

    #[test]
    fn row_key_invalidates_on_same_length_text_newline_note_and_image_changes() {
        let base = RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 600.);
        assert_eq!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 600.));
        assert_ne!(base, RowKey::new("mmmm", "aaaa", "", None, BlockKind::Bullet, 0, 600.));
        let one_line = RowKey::new("ab cd", "", "", None, BlockKind::Bullet, 0, 600.);
        assert_ne!(one_line, RowKey::new("ab\ncd", "", "", None, BlockKind::Bullet, 0, 600.));
        assert_ne!(base, RowKey::new("iiii", "a\nbb", "", None, BlockKind::Bullet, 0, 600.));
        let with_img = RowKey::new("iiii", "aaaa", "img1", Some((560., 216.)), BlockKind::Image, 0, 600.);
        let loaded_img = RowKey::new("iiii", "aaaa", "img1", Some((200., 100.)), BlockKind::Image, 0, 600.);
        let swapped_img = RowKey::new("iiii", "aaaa", "img2", Some((200., 100.)), BlockKind::Image, 0, 600.);
        assert_ne!(with_img, loaded_img);
        assert_ne!(loaded_img, swapped_img);
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Code, 0, 600.));
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 1, 600.));
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 640.));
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
    fn single_row_update_moves_only_that_row_and_the_prefix_after_it() {
        let mut m = HeightMap::default();
        m.reset(vec![0., 20., 20., 20., 40.]);
        m.set(2, 60.);
        assert_eq!((m.sums.prefix(2), m.sums.get(1), m.sums.get(3)), (20., 20., 20.));
        assert_eq!((m.sums.prefix(3), m.sums.total()), (80., 140.));
        m.set(2, 60.2);
        assert_eq!(m.sums.get(2), 60., "sub-half-pixel drift is ignored");
        m.freeze(true);
        m.set(2, 20.);
        assert_eq!(m.sums.total(), 140.);
        m.freeze(false);
        assert_eq!(m.sums.total(), 100.);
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
    fn narrow_width_wrapping_wraps_tightly() {
        let one = |_| 1.;
        assert_eq!(wrap_lines("", 0., one), 1);
        assert_eq!(wrap_lines("abcd", 0.5, one), 4);
        assert_eq!(wrap_lines("abcd", 0., one), 4);
        assert_eq!(wrap_lines("abcd", -20., one), 4);
        assert_eq!(wrap_lines("a\nb\nc", -10., one), 3);
        assert_eq!(wrap_lines("一二三", 0.5, one), 3);
        assert_eq!(wrap_lines("a\u{0301}b", 0., |c| if c == '\u{0301}' { 0. } else { 1. }), 2);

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
