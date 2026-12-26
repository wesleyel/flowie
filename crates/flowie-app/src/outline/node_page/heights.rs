//! The outline's height map for virtualized list scrolling and scrollbar accuracy.

use std::cell::{Cell, OnceCell, Ref, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use flowie_core::{markup, BlockKind, DisplayRow, NodeId, NodeIdMap, NodeIdSet, Tree, ROOT};
use flowie_editor::heights::RowKey;
use gpui::{px, App, Bounds, Context, ListOffset, ListState, Pixels, Window};
use scrollmap::{wrap_lines, HeightMap};

use crate::page::{in_content_column, outline_marker_width, row_metrics_with, OutlineGrid, OUTLINE_MARKER_GAP, PAD_X};
use flowie_ui::config::LineSpacing;
use flowie_ui::platform::Instant;
use flowie_ui::ui::anim::Channel;
use flowie_ui::ui::theme::{ActiveTheme, ContentMetrics, Fonts};

use super::rows::{query_chip_height, MarkLayout};
use super::{NodePage, HEAD};

const MIN_TEXT_WIDTH: f32 = 16.;
// Regular outlines settle in one render. On large pages keep prediction out of the input path.
const EAGER_ROWS: usize = 256;
const FAST_SEED_LIMIT: usize = 20_000;
const LOCAL_ABOVE: usize = 96;
const LOCAL_BELOW: usize = 64;
const REFINE_BUDGET: Duration = Duration::from_millis(2);
const MAX_ROWS_PER_FRAME: usize = 2048;
/// How far above an edited row to look for the headings that count it. Farther ones are
/// measured again when they are next drawn.
const MAX_SUMMARY_WALK: usize = 4096;

fn fast_line_count(text: &str, width: f32, font_size: f32, mono: bool) -> usize {
    if text.is_empty() {
        return 1;
    }
    let width = width.max(1.);
    let per_byte = if text.is_ascii() { font_size * if mono { 0.60 } else { 0.48 } } else { font_size * if mono { 0.50 } else { 0.38 } };
    if !text.as_bytes().contains(&b'\n') {
        ((text.len() as f32 * per_byte) / width).ceil().max(1.) as usize
    } else {
        text.split('\n').map(|line| ((line.len() as f32 * per_byte) / width).ceil().max(1.) as usize).sum::<usize>().max(1)
    }
}

/// The rows above `ix` whose own summary counts it.
fn summarizing_rows(display: &[DisplayRow], ix: usize) -> impl Iterator<Item = usize> + '_ {
    let mut depth = display.get(ix).map_or(0, |d| d.row.depth);
    let mut above = ix;
    let end = ix.saturating_sub(MAX_SUMMARY_WALK);
    std::iter::from_fn(move || {
        while depth > 0 && above > end {
            above -= 1;
            let level = display[above].row.depth;
            if level < depth {
                depth = level;
                if level < flowie_doc::summary::PROGRESS_LEVELS {
                    return Some(above);
                }
            }
        }
        None
    })
}

pub(super) fn row_text_width(column: f32, depth: u16, kind: BlockKind, content: &ContentMetrics) -> f32 {
    let extra = match kind {
        BlockKind::Quote => 12.,
        BlockKind::Code => 16.,
        _ => 0.,
    };
    let left = OutlineGrid::new(column, content).row_left(depth);
    (column - left - PAD_X - outline_marker_width(content) - OUTLINE_MARKER_GAP - extra).max(MIN_TEXT_WIDTH)
}

struct Cached {
    key: RowKey,
    predicted: f64,
    measured: Option<f64>,
}

fn scroll_px(map: &HeightMap, list: &ListState) -> f64 {
    scrollmap::gpui::list_scroll_px(map, list)
}

fn max_scroll(map: &HeightMap, list: &ListState) -> f64 {
    scrollmap::gpui::list_max_scroll(map, list)
}

fn scroll_list_to(map: &HeightMap, list: &ListState, top_px: f64) {
    scrollmap::gpui::scroll_list_to(map, list, top_px);
}

/// Apply a real pixel delta to the current logical anchor. No absolute coordinate survives
/// a frame: layout, a scrollbar jump or remeasurement can change the anchor. Returns false
/// when movement should stop in this direction.
#[cfg(test)]
pub(super) fn scroll_by(map: &HeightMap, list: &ListState, delta: Pixels) -> bool {
    scrollmap::gpui::scroll_list_by(map, list, delta)
}

#[derive(Default)]
pub struct Heights {
    map: Rc<RefCell<HeightMap>>,
    pub(super) dirty: bool,
    /// Source nodes whose own text, note or image changed since the last prepaint. Cheaper than
    /// `dirty`: only the display rows showing them are recomputed.
    dirty_sources: Vec<NodeId>,
    rows: NodeIdMap<Cached>,
    /// Per-display-row flags indicating `predict_row_height` or real layout measurement ran.
    refined: Vec<bool>,
    pub(super) refined_count: usize,
    last_anchor: usize,
    refine_dist: usize,
    refine_cursor: usize,
    /// Small newly inserted ranges take priority over the off-screen sweep.
    inserted: Range<usize>,
    revision: u64,
    content_rev: u64,
    /// The list's last paint may predate a splice, edit, or page/column change.
    pub(super) bounds_stale: bool,
    zoom: Option<(NodeId, bool)>,
    pub(super) edges: (Option<f64>, Option<f64>),
    /// Advance widths per font (size, bold, family, heading), resolved once per font.
    glyphs: HashMap<(u32, bool, &'static str, bool), GlyphTable>,
    pub(crate) column: f32,
    line_spacing: LineSpacing,
    typography: Option<(ContentMetrics, Fonts, f32)>,
    template_slots: OnceCell<NodeIdMap<usize>>,
    pub(super) link_counts: super::footer::RowLinkCounts,
    scroll_epoch: Rc<Cell<u64>>,
    reset_epoch: Rc<Cell<u64>>,
}

impl Heights {
    fn template_index(entries: &[flowie_core::TemplateEntry]) -> NodeIdMap<usize> {
        let mut slots = NodeIdMap::default();
        for (ix, item) in entries.iter().enumerate() {
            if item.id != ROOT {
                // DocumentSession::template_entry resolves the first matching id.
                slots.entry(item.id).or_insert(ix);
            }
        }
        slots
    }

    pub(super) fn template_slot(&self, src: NodeId, entries: &[flowie_core::TemplateEntry]) -> Option<usize> {
        self.template_slots.get_or_init(|| Self::template_index(entries)).get(&src).copied()
    }

    /// Local edits, sync and workspace replacement all publish template changes.
    /// Reorder/rename only changes labels, not their fixed slot widths.
    pub(super) fn sync_template_slots(&mut self, entries: &[flowie_core::TemplateEntry]) {
        self.link_counts = Default::default();
        let Some(old) = self.template_slots.take() else { return };
        let next = Self::template_index(entries);
        let removed = old.keys().filter(|id| !next.contains_key(*id));
        let added = next.keys().filter(|id| !old.contains_key(*id));
        for src in removed.chain(added) {
            if self.dirty_sources.len() >= 64 {
                self.invalidate();
                break;
            }
            self.invalidate_row(*src);
        }
        self.template_slots = OnceCell::from(next);
    }

    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub fn invalidate_fonts(&mut self) {
        self.glyphs.clear();
        self.rows.clear();
        self.edges = (None, None);
        self.dirty = true;
    }

    pub(super) fn note_scroll(&self) {
        self.scroll_epoch.set(self.scroll_epoch.get().wrapping_add(1));
    }

    pub(super) fn note_layout_reset(&self) {
        self.reset_epoch.set(self.reset_epoch.get().wrapping_add(1));
    }

    fn reset_refinement(&mut self, len: usize) {
        self.refined.clear();
        self.refined.resize(len, false);
        self.refined_count = 0;
        self.last_anchor = 0;
        self.refine_dist = 0;
        self.refine_cursor = 0;
    }

    fn mark_refined(&mut self, ix: usize) {
        if let Some(done) = self.refined.get_mut(ix) {
            if !*done {
                *done = true;
                self.refined_count += 1;
            }
        }
    }

    /// Predict `ix` again in the next pass, which keeps its height if nothing about it changed.
    fn unrefine(&mut self, ix: usize) {
        if let Some(done) = self.refined.get_mut(ix) {
            if std::mem::take(done) {
                self.refined_count -= 1;
                self.refine_cursor = self.refine_cursor.min(ix);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn is_refined(&self, ix: usize) -> bool {
        self.refined.get(ix).copied().unwrap_or(false)
    }

    fn splice_refinement(&mut self, removed: Range<usize>, inserted_len: usize) {
        let removed_done = self.refined.get(removed.clone()).map_or(0, |slice| slice.iter().filter(|&&b| b).count());
        self.refined_count = self.refined_count.saturating_sub(removed_done);
        if removed.end <= self.refined.len() {
            let delta = inserted_len as isize - removed.len() as isize;
            self.refined.splice(removed.clone(), std::iter::repeat_n(false, inserted_len));
            let new_len = self.refined.len();
            if self.refine_cursor > removed.end {
                self.refine_cursor = self.refine_cursor.saturating_add_signed(delta).min(new_len);
            } else if self.refine_cursor > removed.start {
                self.refine_cursor = removed.start.min(new_len);
            }
            if !self.inserted.is_empty() {
                self.refine_cursor = self.refine_cursor.min(self.inserted.start).min(new_len);
            }
            if inserted_len > EAGER_ROWS {
                self.refine_dist = 0;
                self.refine_cursor = self.refine_cursor.min(removed.start).min(new_len);
            }
        } else {
            let len = self.map.borrow().sums.len().saturating_sub(HEAD + 1);
            self.reset_refinement(len);
        }
    }

    /// Backlinks count records, not occurrences. Only the first reference
    /// from a record (or removal of its last) changes the target's rail.
    pub(super) fn invalidate_backlinks(&mut self, tree: &Tree, changes: &[flowie_core::tree::Change]) {
        use flowie_core::tree::{Edit, Value};
        if self.dirty {
            return;
        }

        // Keep the first old value of each changed field; the current tree
        // holds its final value, including for a coalesced undo or redo.
        let mut originals: NodeIdMap<[Option<&str>; 2]> = NodeIdMap::default();
        for change in changes {
            let Edit::Set(patch) = &change.edit else { continue };
            let (field, old, new) = match (&patch.before, &patch.after) {
                (Value::Text(a), Value::Text(b)) => (0, a, b),
                (Value::Note(a), Value::Note(b)) => (1, a, b),
                _ => continue,
            };
            if change.id != ROOT && (old.contains("flowie:") || new.contains("flowie:")) {
                originals.entry(change.id).or_default()[field].get_or_insert(old.as_ref());
            }
        }

        // Match the core index, including escape, code and malformed-link
        // handling. Plain prose above needs no allocation or markup parse.
        fn collect(raw: &str, out: &mut NodeIdSet) {
            if !raw.contains("flowie:") {
                return;
            }
            for run in markup::parse(raw) {
                if let markup::Kind::Link { url } = run.kind {
                    if let Some(id) = url.strip_prefix("flowie:").and_then(|s| s.parse().ok()) {
                        out.insert(id);
                    }
                }
            }
        }

        let mut delta: NodeIdMap<i32> = NodeIdMap::default();
        for (id, [text, note]) in originals {
            let Some(node) = tree.get(id) else { continue };
            let mut before = NodeIdSet::default();
            let mut after = NodeIdSet::default();
            let mut unchanged = "";
            for (old, current) in [(text, node.text.as_str()), (note, node.note.as_str())] {
                if let Some(old) = old {
                    collect(old, &mut before);
                    collect(current, &mut after);
                } else {
                    unchanged = current;
                }
            }
            if before == after {
                continue;
            }
            // The other field can still point to the same destination.
            let mut shared = NodeIdSet::default();
            collect(unchanged, &mut shared);
            for &target in before.symmetric_difference(&after) {
                if !shared.contains(&target) {
                    *delta.entry(target).or_default() += if after.contains(&target) { 1 } else { -1 };
                }
            }
        }
        for (target, change) in delta {
            // Rails read link_count(source). refresh_dirty_rows expands a
            // source to all its real and virtual occurrences in one pass.
            if change == 0 || target == ROOT || !tree.contains(target) || tree.source(target) != target {
                continue;
            }
            if self.dirty_sources.len() >= 64 {
                self.invalidate();
                return;
            }
            self.invalidate_row(target);
        }
    }

    /// Mark one source node's content as changed (typing). Display rows showing it are
    /// re-predicted on the next prepaint; every other row keeps its cached height.
    pub fn invalidate_row(&mut self, src: NodeId) {
        if !self.dirty && !self.dirty_sources.contains(&src) {
            self.dirty_sources.push(src);
        }
    }

    pub(super) fn sync_revision(&mut self, revision: u64, content_rev: u64) {
        self.revision = revision;
        self.content_rev = content_rev;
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
        let title_h = self.typography.map_or(54., |(c, _, _)| c.title.line_height + 20.);
        measured.unwrap_or(if zoom == ROOT && !empty_hint { 8. } else { f64::from(title_h) })
    }

    fn prune(&mut self, tree: &Tree, display_len: usize, virtual_rows: &[NodeId]) {
        let limit = tree.len().saturating_add(display_len).saturating_add(256);
        if self.rows.len() > limit {
            let live_virtuals: NodeIdSet = virtual_rows.iter().copied().collect();
            self.rows.retain(|id, _| if id.is_virtual() { live_virtuals.contains(id) } else { tree.contains(*id) });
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

    pub(super) fn page_step(list: &ListState, fraction: f32) -> f32 {
        let view = Self::viewport_height(list);
        if view <= 0. {
            return 0.;
        }
        (view * fraction.clamp(0.1, 1.0)).max(40.).min(view)
    }

    pub(super) fn item_span(&self, item_ix: usize) -> Option<(f32, f32)> {
        let map = self.map.borrow();
        (item_ix < map.sums.len()).then(|| (map.sums.prefix(item_ix) as f32, map.sums.get(item_ix) as f32))
    }

    pub(super) fn item_at_px(&self, y_px: f32) -> Option<usize> {
        let map = self.map.borrow();
        (!map.sums.is_empty()).then(|| map.sums.find(f64::from(y_px.max(0.))).0)
    }

    /// Item rendering already runs under ListState's mutable layout borrow.
    /// These counters are safe to sample there without borrowing the list again.
    pub(super) fn viewport_epoch(&self) -> (u64, u64) {
        (self.scroll_epoch.get(), self.reset_epoch.get())
    }

    pub(super) fn scroll_to_px(&self, list: &ListState, top_px: f32) -> bool {
        let map = self.map.borrow();
        if map.sums.is_empty() {
            return false;
        }
        scroll_list_to(&map, list, f64::from(top_px));
        true
    }

    pub fn scroll_model(&self, list: &ListState, title_settle_suppressed: Rc<Cell<bool>>) -> Rc<dyn flowie_ui::ui::scrollbar::ScrollModel> {
        Rc::new(MappedScroll {
            list: list.clone(),
            map: self.map.clone(),
            scroll_epoch: self.scroll_epoch.clone(),
            reset_epoch: self.reset_epoch.clone(),
            title_settle_suppressed,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn predict_content_height(
        &mut self,
        raw: &str,
        code: bool,
        width: f32,
        size: f32,
        line_h: f32,
        bold: bool,
        heading: bool,
        theme: &flowie_ui::ui::theme::Theme,
        window: &Window,
    ) -> f32 {
        let family = if code {
            theme.fonts.mono
        } else if heading {
            theme.fonts.heading
        } else {
            theme.fonts.content
        };
        if code {
            return self.count_lines(raw, width, size, bold, family, false, theme, window) as f32 * line_h;
        }
        if !raw.contains("$$") {
            let plain = markup::plain_text_cow(raw);
            return self.count_lines(&plain, width, size, bold, family, heading, theme, window) as f32 * line_h;
        }
        let mfs = size * flowie_ui::text::rich::MATH_SCALE;
        let mut buf = String::new();
        let mut total = 0.0_f32;
        let mut any_block = false;
        let mut after_block = false;
        for run in markup::parse(raw) {
            match run.kind {
                markup::Kind::Marker => {}
                markup::Kind::Math { source, display: true } => {
                    let src = &raw[source];
                    if !src.trim().is_empty() {
                        if let Ok(laid) = flowie_ui::text::rich::layout_math(src, true) {
                            let s = if after_block { buf.strip_prefix('\n').unwrap_or(&buf) } else { &buf };
                            if !s.is_empty() {
                                let seg = s.strip_suffix('\n').unwrap_or(s);
                                total += self.count_lines(seg, width, size, bold, family, heading, theme, window) as f32 * line_h;
                            }
                            buf.clear();
                            total += (laid.total_height() * mfs + 8.0).max(line_h);
                            any_block = true;
                            after_block = true;
                            continue;
                        }
                    }
                    buf.push_str(&raw[run.range]);
                }
                _ => buf.push_str(&raw[run.range]),
            }
        }
        if !any_block {
            return self.count_lines(&buf, width, size, bold, family, heading, theme, window) as f32 * line_h;
        }
        let tail = if after_block { buf.strip_prefix('\n').unwrap_or(&buf) } else { &buf };
        if !tail.is_empty() {
            total += self.count_lines(tail, width, size, bold, family, heading, theme, window) as f32 * line_h;
        }
        total
    }

    #[allow(clippy::too_many_arguments)]
    fn count_lines(
        &mut self,
        text: &str,
        width: f32,
        size: f32,
        bold: bool,
        family: &'static str,
        heading: bool,
        theme: &flowie_ui::ui::theme::Theme,
        window: &Window,
    ) -> usize {
        let system = window.text_system();
        let size_key = (size * 4.).round() as u32;
        let table = self.glyphs.entry((size_key, bold, family, heading)).or_insert_with(|| {
            let mut font = window.text_style().font();
            if bold {
                font.weight = gpui::FontWeight::BOLD;
            }
            if heading {
                font = theme.heading_font(font);
            } else {
                font.family = family.into();
            }
            GlyphTable { font: system.resolve_font(&font), ascii: [f32::NAN; 128], other: HashMap::default() }
        });
        wrap_lines(text, width, |ch| table.advance(system, size, ch))
    }
}

/// One font's advance widths. Counting a row's lines looks up every character: keying one
/// map by (char, size, weight, family) hashed the family name per character.
struct GlyphTable {
    font: gpui::FontId,
    ascii: [f32; 128],
    other: HashMap<char, f32, std::hash::BuildHasherDefault<CharHasher>>,
}

impl GlyphTable {
    fn advance(&mut self, system: &gpui::WindowTextSystem, size: f32, ch: char) -> f32 {
        let font = self.font;
        let measure = || system.advance(font, px(size), ch).map_or(size * 0.5, |advance| f32::from(advance.width));
        match self.ascii.get_mut(ch as usize) {
            Some(w) => {
                if w.is_nan() {
                    *w = measure();
                }
                *w
            }
            None => *self.other.entry(ch).or_insert_with(measure),
        }
    }
}

/// A multiplicative hash for `char` keys: one multiply instead of SipHash per character.
#[derive(Default)]
struct CharHasher(u64);

impl std::hash::Hasher for CharHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(n)).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// Actual previous layout, not the prediction for the newly typed text.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct VisibleEdit {
    id: NodeId,
    editor: Bounds<Pixels>,
    item: usize,
    row: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    anchor: ListOffset,
    reset: u64,
}

struct MappedScroll {
    list: ListState,
    map: Rc<RefCell<HeightMap>>,
    scroll_epoch: Rc<Cell<u64>>,
    reset_epoch: Rc<Cell<u64>>,
    title_settle_suppressed: Rc<Cell<bool>>,
}

impl flowie_ui::ui::scrollbar::ScrollModel for MappedScroll {
    fn top(&self) -> f64 {
        scroll_px(&self.map.borrow(), &self.list)
    }

    fn max(&self) -> f64 {
        max_scroll(&self.map.borrow(), &self.list)
    }

    fn set_top(&self, top: f64) {
        self.title_settle_suppressed.set(false);
        self.scroll_epoch.set(self.scroll_epoch.get().wrapping_add(1));
        scroll_list_to(&self.map.borrow(), &self.list, top);
    }

    fn drag(&self, on: bool) {
        self.map.borrow_mut().freeze(on);
    }

    fn activity(&self) -> Option<(u64, u64)> {
        Some((self.scroll_epoch.get(), self.reset_epoch.get()))
    }
}

fn row_texts<'a>(edit: Option<&'a super::Edit>, id: NodeId, src: &'a flowie_core::Node) -> (&'a str, &'a str) {
    match edit {
        Some(e) if e.target == super::Target::Text(id) => {
            (e.preedit.as_ref().map_or(src.text.as_str(), |p| p.text.as_str()), src.note.as_str())
        }
        Some(e) if e.target == super::Target::Note(id) => {
            (src.text.as_str(), e.preedit.as_ref().map_or(src.note.as_str(), |p| p.text.as_str()))
        }
        _ => (src.text.as_str(), src.note.as_str()),
    }
}

impl NodePage {
    pub(super) fn is_scroll_active(&self) -> bool {
        self.wheel.running() || self.scroll_active
    }

    pub(super) fn mark_scroll_active(&mut self, cx: &mut Context<Self>) {
        const SCROLL_IDLE_COOLDOWN: Duration = Duration::from_millis(120);
        self.scroll_active = true;
        self.scroll_idle_deadline = Some(cx.background_executor().now() + SCROLL_IDLE_COOLDOWN);
        // Cancel any sleeping background refinement immediately so scrolling never wakes an 8ms loop;
        // the cooldown task resumes refinement once scrolling settles if work remains.
        self.refine_task = None;
        if self.scroll_idle_task.is_some() {
            return;
        }
        #[cfg(test)]
        {
            self.scroll_idle_spawns += 1;
        }
        self.scroll_idle_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let sleep_for = this
                    .read_with(cx, |this, _| {
                        this.scroll_idle_deadline
                            .filter(|_| this.scroll_active)
                            .map(|deadline| deadline.saturating_duration_since(cx.background_executor().now()))
                    })
                    .ok()
                    .flatten();
                match sleep_for {
                    Some(dur) if !dur.is_zero() => {
                        cx.background_executor().timer(dur).await;
                        #[cfg(test)]
                        let _ = this.read_with(cx, |this, _| {
                            this.scroll_idle_wakeups.set(this.scroll_idle_wakeups.get() + 1);
                        });
                    }
                    _ => break,
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.scroll_active = false;
                this.scroll_idle_deadline = None;
                this.scroll_idle_task = None;
                if this.needs_height_refinement(cx) {
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn needs_height_refinement(&self, cx: &App) -> bool {
        self.heights.refined_count < self.model.display.len()
            && !self.heights.map.borrow().is_frozen()
            && !cx.has_active_drag()
            && !self.is_scroll_active()
    }

    /// Capture both the list item and the actual painted editor. A hidden
    /// editor can move the list to its row before rendering: reject clipped
    /// rows and stale editors that no longer sit inside that row.
    fn painted_edit(&self, item: usize) -> Option<VisibleEdit> {
        let id = self.model.display.get(item.checked_sub(HEAD)?)?.row.id;
        let edit = self.edit.as_ref()?;
        if edit.target != super::Target::Text(id) || edit.marked.is_some() {
            return None;
        }
        let editor = edit.layout.as_ref()?.bounds();
        let row = self.list.bounds_for_item(item)?;
        let viewport = self.list.viewport_bounds();
        if row.top() <= viewport.top() || row.bottom() >= viewport.bottom() || editor.top() < row.top() || editor.bottom() > row.bottom() {
            return None;
        }
        Some(VisibleEdit { id, editor, item, row, viewport, anchor: self.list.logical_scroll_top(), reset: self.heights.reset_epoch.get() })
    }

    fn visible_edit(&self, cx: &App) -> Option<VisibleEdit> {
        let [id] = self.heights.dirty_sources.as_slice() else { return None };
        if !self.reveal_input_caret
            || self.heights.dirty
            || self.heights.bounds_stale
            || self.heights.map.borrow().is_frozen()
            || self.is_animating()
            || cx.has_active_drag()
            || !self.model.query.is_empty()
            || !self.model.virtual_rows.is_empty()
            || self.config.read(cx).config().typewriter_mode
        {
            return None;
        }
        let tree = &self.session.read(cx).ws.tree;
        if !matches!(tree.get(*id)?.kind, BlockKind::Bullet | BlockKind::Todo) || !tree.mirrors_of(*id).is_empty() {
            return None;
        }
        let old = self.painted_edit(self.list_item_in(*id, tree)?)?;
        let measured = self.heights.rows.get(id)?.measured?;
        (old.id == *id && measured == f64::from(f32::from(old.row.size.height))).then_some(old)
    }

    /// The list prepaints every visible item before the input canvas paints.
    /// Only a freshly painted editor with unchanged geometry can settle now.
    pub(super) fn settle_visible_edit(&mut self, old: VisibleEdit, window: &Window, cx: &App) {
        if self.reveal_input_caret || self.painted_edit(old.item) != Some(old) || self.measure_drawn_items(cx) {
            window.request_animation_frame();
        }
    }

    pub(super) fn sync_heights_for_bounds(&mut self, bounds_w: f32, window: &Window, cx: &mut Context<Self>) {
        if bounds_w <= 0. {
            return;
        }
        let column = self.column_layout_for(bounds_w, cx).column;
        let theme = cx.theme();
        if (column - self.heights.column).abs() >= 1.
            || (column != self.heights.column
                && OutlineGrid::new(column, &theme.content) != OutlineGrid::new(self.heights.column, &theme.content))
        {
            self.sync_heights(bounds_w, window, cx);
            if self.needs_height_refinement(cx) {
                if self.model.display.len() <= EAGER_ROWS {
                    window.request_animation_frame();
                } else {
                    self.refine_when_idle(window, cx);
                }
            }
            window.request_animation_frame();
        }
    }

    pub(super) fn update_heights(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<VisibleEdit> {
        let visible = self.visible_edit(cx);
        let list_w = f32::from(self.list.viewport_bounds().size.width);
        let needs_measurement = self.sync_heights(list_w, window, cx);
        if needs_measurement && visible.is_none() {
            window.request_animation_frame();
        }
        if self.needs_height_refinement(cx) {
            if self.model.display.len() <= EAGER_ROWS {
                window.request_animation_frame();
            } else {
                self.refine_when_idle(window, cx);
            }
        }
        visible
    }

    /// Refine the rest of a large page's height estimates between frames. Asking for frames
    /// until every row was refined redrew the whole window 120+ times after each zoom, search
    /// or reset of a large page; the estimates only feed the scrollbar and scroll arithmetic,
    /// so they are refined without drawing, and the scrollbar catches up a few times a second.
    fn refine_when_idle(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.refine_task.is_some() {
            return;
        }
        self.refine_task = Some(cx.spawn_in(window, async move |page, cx| {
            let mut shown = Instant::now();
            loop {
                cx.background_executor().timer(Duration::from_millis(8)).await;
                let more = page.update_in(cx, |p, window, cx| {
                    #[cfg(test)]
                    {
                        p.refine_wakeups += 1;
                    }
                    if p.heights.refined_count >= p.model.display.len() {
                        return false;
                    }
                    // A frame is due to sync the map with new rows first; dragging and wheel
                    // scrolling pause refinement.
                    if !p.heights.dirty && p.heights.dirty_sources.is_empty() && p.needs_height_refinement(cx) {
                        let spacing = p.config.read(cx).config().line_spacing;
                        p.refine_estimates(spacing, window, cx);
                        let done = p.heights.refined_count >= p.model.display.len();
                        if done || shown.elapsed() >= Duration::from_millis(250) {
                            shown = Instant::now();
                            cx.notify();
                        }
                        return !done;
                    }
                    !(p.is_scroll_active() || p.heights.dirty || !p.heights.dirty_sources.is_empty())
                });
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
            let _ = page.update_in(cx, |p, window, cx| {
                p.refine_task = None;
                if !p.heights.dirty && p.heights.dirty_sources.is_empty() && p.needs_height_refinement(cx) {
                    p.refine_when_idle(window, cx);
                }
            });
        }));
    }

    /// Returns true when the next paint will provide fresh viewport measurements.
    pub(super) fn sync_heights(&mut self, list_w: f32, window: &Window, cx: &App) -> bool {
        let list_w = self.sidebar_motion_width.unwrap_or(list_w);
        if list_w <= 0. {
            return self.heights.dirty;
        }
        let line_spacing = self.config.read(cx).config().line_spacing;
        let column = self.column_layout_for(list_w, cx).column;
        let has_header =
            (self.model.rows.is_empty() && !self.model.query.is_empty()) || (self.model.zoom == ROOT && self.root_title.is_some());
        self.heights.sync_zoom(self.model.zoom, has_header);
        let theme = cx.theme();
        let typography = Some((theme.content, theme.fonts, theme.ui_scale));
        // A subpixel resize can move the last usable slot by a full pitch.
        if (column - self.heights.column).abs() >= 1.
            || self.heights.line_spacing != line_spacing
            || self.heights.typography != typography
            || (column != self.heights.column
                && OutlineGrid::new(column, &theme.content) != OutlineGrid::new(self.heights.column, &theme.content))
        {
            self.heights.column = column;
            self.heights.typography = typography;
            self.heights.line_spacing = line_spacing;
            self.heights.invalidate_fonts();
        }
        if self.heights.dirty {
            self.heights.dirty = false;
            {
                let tree = &self.session.read(cx).ws.tree;
                self.heights.prune(tree, self.model.display.len(), &self.model.virtual_rows);
            }
            let mut values = Vec::with_capacity(self.model.display.len() + HEAD + 1);
            values.push(self.heights.header_height(self.model.zoom, has_header));
            self.seed_heights_into(&self.model.display, 0..self.model.display.len(), &mut values, cx);
            values.push(self.heights.edges.1.unwrap_or_else(|| self.default_footer_height(window, cx)));
            self.heights.map.borrow_mut().reset(values);
            self.heights.reset_refinement(self.model.display.len());
            self.heights.inserted = 0..0;
            {
                let tree = &self.session.read(cx).ws.tree;
                self.heights.revision = tree.revision();
                self.heights.content_rev = tree.content_rev();
            }
            self.heights.bounds_stale = true;
            self.heights.note_layout_reset();
        }
        // Bounds available during render come from the previous paint. Only attribute them to
        // current row content once the list has had a chance to draw the new rows.
        let had_dirty_sources = !self.heights.dirty_sources.is_empty();
        let stale = std::mem::take(&mut self.heights.bounds_stale) || had_dirty_sources;
        if !stale {
            self.measure_drawn_items(cx);
        }
        if had_dirty_sources {
            self.refresh_dirty_rows(line_spacing, window, cx);
        }
        if !had_dirty_sources || self.model.display.len() <= EAGER_ROWS {
            self.refine_estimates(line_spacing, window, cx);
        }
        stale
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_single_row(
        &self,
        d: DisplayRow,
        fast_per_row: bool,
        has_cached: bool,
        has_queries: bool,
        check_unmeasured_queries: bool,
        fallback: f64,
        column: f32,
        spacing: LineSpacing,
        theme: &flowie_ui::ui::theme::Theme,
        cx: &App,
    ) -> f64 {
        if d.leaving {
            return 0.;
        }
        let cached = has_cached.then(|| self.heights.rows.get(&d.row.id)).flatten();
        if has_queries
            && (fast_per_row || check_unmeasured_queries || cached.is_some())
            && self.session.read(cx).ws.tree.is_inline_query(d.row.id)
        {
            if let Some(c) = cached {
                if let Some((key, _)) = self.row_key(d.row.id, d.row.depth, cx) {
                    if c.key == key {
                        return c.measured.unwrap_or(c.predicted);
                    }
                }
            }
            return self.fast_estimate_height(d.row.id, d.row.depth, column, spacing, theme, cx);
        }
        if let Some(c) = cached.filter(|c| c.key.depth == d.row.depth) {
            c.measured.unwrap_or(c.predicted)
        } else if fast_per_row {
            self.fast_estimate_height(d.row.id, d.row.depth, column, spacing, theme, cx)
        } else {
            fallback
        }
    }

    fn seed_heights_into(&self, full_display: &[DisplayRow], range: Range<usize>, out: &mut Vec<f64>, cx: &App) {
        let rows = &full_display[range.clone()];
        if rows.is_empty() {
            return;
        }
        let fast_per_row = rows.len() <= FAST_SEED_LIMIT;
        let fallback = if !fast_per_row { f64::from(self.row_height_hint(rows, cx)) } else { 0. };
        let has_cached = !self.heights.rows.is_empty();
        let has_queries = self.session.read(cx).ws.tree.has_inline_queries();
        let spacing = self.config.read(cx).config().line_spacing;
        let theme = cx.theme();
        let column = self.heights.column.max(MIN_TEXT_WIDTH);

        if !fast_per_row && self.heights.rows.len().saturating_mul(16) < rows.len() {
            let out_base = out.len();
            out.resize(out_base + rows.len(), fallback);
            for &ix in &self.model.leaving_indices {
                if ix >= range.start && ix < range.end {
                    out[out_base + (ix - range.start)] = 0.;
                }
            }
            if !has_cached && !has_queries {
                return;
            }
            if self.model.display_pos.is_ready() {
                for (&id, cached) in &self.heights.rows {
                    let Some(d_ix) = self.model.display_pos.fast_window_lookup(full_display, id) else {
                        continue;
                    };
                    if d_ix < range.start || d_ix >= range.end {
                        continue;
                    }
                    let d = full_display[d_ix];
                    if d.leaving {
                        continue;
                    }
                    if has_queries && self.session.read(cx).ws.tree.is_inline_query(d.row.id) {
                        let h = self.row_key(d.row.id, d.row.depth, cx).filter(|(key, _)| cached.key == *key).map_or_else(
                            || self.fast_estimate_height(d.row.id, d.row.depth, column, spacing, &theme, cx),
                            |_| cached.measured.unwrap_or(cached.predicted),
                        );
                        out[out_base + (d_ix - range.start)] = h;
                    } else if cached.key.depth == d.row.depth {
                        out[out_base + (d_ix - range.start)] = cached.measured.unwrap_or(cached.predicted);
                    }
                }
                if has_queries {
                    let query_ids: Vec<NodeId> = {
                        let tree = &self.session.read(cx).ws.tree;
                        tree.inline_query_sources().flat_map(|qid| std::iter::once(qid).chain(tree.mirrors_of(qid))).collect()
                    };
                    for qid in query_ids {
                        if let Some(d_ix) = self.model.display_pos.fast_window_lookup(full_display, qid) {
                            if d_ix >= range.start && d_ix < range.end && !self.heights.rows.contains_key(&qid) {
                                let d = full_display[d_ix];
                                if !d.leaving {
                                    out[out_base + (d_ix - range.start)] =
                                        self.fast_estimate_height(d.row.id, d.row.depth, column, spacing, &theme, cx);
                                }
                            }
                        }
                    }
                }
            } else {
                let top = self.list.logical_scroll_top().item_ix.saturating_sub(HEAD);
                let win_lo = top.saturating_sub(64).max(range.start).min(range.end);
                let win_hi = top.saturating_add(192).max(range.start).min(range.end);
                for (offset, &d) in full_display[win_lo..win_hi].iter().enumerate() {
                    let d_ix = win_lo + offset;
                    out[out_base + (d_ix - range.start)] =
                        self.seed_single_row(d, false, has_cached, has_queries, true, fallback, column, spacing, &theme, cx);
                }
            }
            return;
        }

        out.reserve(rows.len());
        for &d in rows {
            out.push(self.seed_single_row(d, fast_per_row, has_cached, has_queries, false, fallback, column, spacing, &theme, cx));
        }
    }

    fn fast_estimate_height(
        &self,
        id: NodeId,
        depth: u16,
        column: f32,
        spacing: LineSpacing,
        theme: &flowie_ui::ui::theme::Theme,
        cx: &App,
    ) -> f64 {
        let s = self.session.read(cx);
        let tree = &s.ws.tree;
        let Some(_) = tree.get(id) else {
            return f64::from(spacing.line_h() + 6.0 + 2.0 * spacing.extra_row_pad());
        };
        let src = tree.content(id);
        let kind = src.kind;
        let (font_size, line_h, top_pad) = row_metrics_with(kind, spacing, &theme.content);
        let bottom_pad = 3.0 + spacing.extra_row_pad();
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);
        let code = kind == BlockKind::Code;
        let width = row_text_width(column, depth, kind, &theme.content);
        let image_box = if kind == BlockKind::Image && !src.image.is_empty() {
            self.row_image(id, cx).map(|(_, info)| Self::scaled_image_frame(info, column, depth, &theme.content))
        } else {
            None
        };
        let editing_text = self.edit.as_ref().is_some_and(|e| e.target == super::Target::Text(id));
        let editing_note = self.edit.as_ref().is_some_and(|e| e.target == super::Target::Note(id));
        let query = tree.is_inline_query(id).then(|| self.inline_query_metrics(id, cx)).flatten();
        let (_, _, marks) = self.row_layout(id, depth, width, theme, line_h, image_box.is_some() || query.is_some(), cx);
        let (row_text, row_note) = row_texts(self.edit.as_ref(), id, src);
        let body_h = if let Some((_, img_h)) = image_box {
            let caption_h = if row_text.is_empty() && !editing_text {
                0.
            } else {
                fast_line_count(row_text, marks.text_width, theme.content.note.size, false) as f32 * note_line_h
            };
            img_h + 6. + caption_h
        } else if query.is_some() {
            query_chip_height(line_h, note_line_h)
        } else {
            fast_line_count(row_text, marks.text_width, font_size, code) as f32 * line_h
        };
        let mut h = top_pad + bottom_pad + marks.body_height(body_h, line_h);
        if code {
            h += 8.;
        }
        if !row_note.is_empty() || editing_note {
            h += 2. + fast_line_count(row_note, width, theme.content.note.size, false) as f32 * note_line_h;
        }
        if let Some(m) = query {
            h += Self::inline_query_extra_height(m, note_line_h);
        }
        f64::from(h)
    }

    pub(super) fn has_cached_heights(&self) -> bool {
        !self.heights.rows.is_empty()
    }

    /// The prefix and suffix keep their current measurements when an edit changes row order.
    /// Small local structural edits splice refinement in place and invalidate only the few
    /// content-modified records via `recent_records_since`, reserving full refinement resets
    /// for bulk splices (> 4096 rows) or bulk content changes.
    pub(super) fn splice_height_estimates(&mut self, display: &[DisplayRow], removed: Range<usize>, inserted: Range<usize>, cx: &App) {
        if self.heights.dirty {
            return;
        }
        let (revision, content_rev, recent_ids, query_sources, bulk_content_changed) = {
            let tree = &self.session.read(cx).ws.tree;
            let rev = tree.revision();
            let crev = tree.content_rev();
            let q = if rev != self.heights.revision && tree.has_inline_queries() {
                tree.inline_query_sources().collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            if crev == self.heights.content_rev {
                (rev, crev, Vec::new(), q, false)
            } else if let Some(recent) = tree.recent_records_since(self.heights.content_rev) {
                let mut ids = Vec::new();
                let mut overflow = false;
                for id in recent {
                    if !ids.contains(&id) {
                        if ids.len() >= 64 {
                            overflow = true;
                            break;
                        }
                        ids.push(id);
                    }
                }
                if overflow {
                    (rev, crev, Vec::new(), q, true)
                } else {
                    (rev, crev, ids, q, false)
                }
            } else {
                (rev, crev, Vec::new(), q, true)
            }
        };
        if revision != self.heights.revision || content_rev != self.heights.content_rev {
            self.heights.revision = revision;
            self.heights.content_rev = content_rev;
            self.heights.bounds_stale = true;
        }
        for id in recent_ids {
            self.heights.invalidate_row(id);
        }
        for qid in query_sources {
            self.heights.invalidate_row(qid);
        }
        if removed.is_empty() && inserted.is_empty() {
            if bulk_content_changed {
                self.heights.reset_refinement(display.len());
            }
            return;
        }
        let mut estimates = Vec::with_capacity(inserted.len());
        self.seed_heights_into(display, inserted.clone(), &mut estimates, cx);
        self.heights.map.borrow_mut().splice(removed.start + HEAD..removed.end + HEAD, estimates);
        if bulk_content_changed || removed.len().max(inserted.len()) > 4096 {
            self.heights.reset_refinement(display.len());
        } else {
            self.heights.splice_refinement(removed, inserted.len());
        }
        // The row above gained, lost or folded what follows it, and headings count it.
        if let Some(above) = inserted.start.checked_sub(1) {
            self.heights.unrefine(above);
            for ix in summarizing_rows(display, above) {
                self.heights.unrefine(ix);
            }
        }
        self.heights.inserted = if inserted.len() <= EAGER_ROWS { inserted } else { 0..0 };
        self.heights.bounds_stale = true;
    }

    fn refine_row(&mut self, ix: usize, spacing: LineSpacing, window: &Window, cx: &App) -> bool {
        if ix >= self.model.display.len() || self.heights.refined.get(ix).copied().unwrap_or(true) {
            return false;
        }
        let height = self.row_height(ix, spacing, window, cx);
        self.heights.map.borrow_mut().set(ix + HEAD, height);
        self.heights.mark_refined(ix);
        true
    }

    pub(super) fn refine_around_anchor(&mut self, top: ListOffset, window: &Window, cx: &App) {
        if self.heights.dirty || self.heights.map.borrow().is_frozen() {
            return;
        }
        let n = self.model.display.len();
        if n == 0 || self.heights.refined_count >= n {
            return;
        }
        let spacing = self.config.read(cx).config().line_spacing;
        let anchor = top.item_ix.saturating_sub(HEAD).min(n);
        let above_start = anchor.saturating_sub(LOCAL_ABOVE);
        for ix in (above_start..anchor).rev() {
            self.refine_row(ix, spacing, window, cx);
        }
        let below_end = (anchor + LOCAL_BELOW).min(n);
        for ix in anchor..below_end {
            self.refine_row(ix, spacing, window, cx);
        }
    }

    fn refine_estimates(&mut self, spacing: LineSpacing, window: &Window, cx: &App) {
        // Scrollbar dragging, bullet dragging, or active scrolling needs crisp frame
        // pacing; resume off-screen refinement once interaction settles.
        if self.heights.map.borrow().is_frozen() || cx.has_active_drag() || self.is_scroll_active() {
            return;
        }
        let n = self.model.display.len();
        if n == 0 {
            return;
        }
        let start = Instant::now();
        let mut steps = 0usize;
        while let Some(ix) = self.heights.inserted.next() {
            if self.refine_row(ix, spacing, window, cx) {
                steps += 1;
                if n > EAGER_ROWS && steps % 16 == 15 && start.elapsed() >= REFINE_BUDGET {
                    return;
                }
            }
        }
        if self.heights.refined_count >= n {
            return;
        }
        let anchor = self.list.logical_scroll_top().item_ix.saturating_sub(HEAD).min(n);
        let above_start = anchor.saturating_sub(LOCAL_ABOVE);
        for ix in (above_start..anchor).rev() {
            if self.refine_row(ix, spacing, window, cx) {
                steps += 1;
                if n > EAGER_ROWS && steps.is_multiple_of(16) && start.elapsed() >= REFINE_BUDGET {
                    return;
                }
            }
        }
        let below_end = (anchor + LOCAL_BELOW).min(n);
        for ix in anchor..below_end {
            if self.refine_row(ix, spacing, window, cx) {
                steps += 1;
                if n > EAGER_ROWS && steps.is_multiple_of(16) && start.elapsed() >= REFINE_BUDGET {
                    return;
                }
            }
        }
        if anchor.abs_diff(self.heights.last_anchor) > 32 {
            self.heights.last_anchor = anchor;
            self.heights.refine_dist = 0;
        }
        let mut iters = 0usize;
        while steps < MAX_ROWS_PER_FRAME && self.heights.refined_count < n {
            let dist = self.heights.refine_dist;
            let left = above_start.checked_sub(dist + 1);
            let right = (below_end + dist < n).then_some(below_end + dist);
            if left.is_none() && right.is_none() {
                while self.heights.refine_cursor < n && steps < MAX_ROWS_PER_FRAME {
                    let ix = self.heights.refine_cursor;
                    self.heights.refine_cursor += 1;
                    if self.refine_row(ix, spacing, window, cx) {
                        steps += 1;
                        iters += 1;
                        if n > EAGER_ROWS && iters.is_multiple_of(16) && start.elapsed() >= REFINE_BUDGET {
                            return;
                        }
                    }
                }
                break;
            }
            if let Some(ix) = left {
                if self.refine_row(ix, spacing, window, cx) {
                    steps += 1;
                }
            }
            if let Some(ix) = right {
                if self.refine_row(ix, spacing, window, cx) {
                    steps += 1;
                }
            }
            self.heights.refine_dist += 1;
            iters += 1;
            if n > EAGER_ROWS && iters.is_multiple_of(16) && start.elapsed() >= REFINE_BUDGET {
                break;
            }
        }
    }

    pub(super) fn measure_item_layout(&mut self, ix: usize, viewport_w: Option<f32>, window: &mut Window, cx: &mut Context<Self>) -> f64 {
        let list_w = viewport_w.unwrap_or_else(|| {
            let w = f32::from(self.list.viewport_bounds().size.width);
            if w > 0. {
                w
            } else {
                self.pane_width(window, cx)
            }
        });
        let max_width = self.config.read(cx).config().content_width.max_px_for_theme(&cx.theme());
        let gutter = self.column_layout_for(list_w, cx).gutter;
        let mut el = in_content_column(max_width, gutter, self.render_row(ix, window, cx));
        let h = f64::from(f32::from(
            el.layout_as_root(gpui::size(gpui::AvailableSpace::Definite(px(list_w)), gpui::AvailableSpace::MinContent), window, cx).height,
        ));
        self.record_measured_item(ix, h, cx);
        h
    }

    fn record_measured_item(&mut self, ix: usize, h: f64, cx: &App) {
        let count = self.model.display.len() + HEAD + 1;
        if ix == 0 {
            self.heights.edges.0 = Some(h);
        } else if ix + 1 == count {
            self.heights.edges.1 = Some(h);
        } else if let Some(&d) = self.model.display.get(ix.saturating_sub(HEAD)) {
            let moving = d.leaving || self.anims.t(d.row.id, Channel::Enter).is_some_and(|t| t < 1.);
            if moving {
                return;
            }
            if let Some((key, _)) = self.row_key(d.row.id, d.row.depth, cx) {
                self.heights.rows.insert(d.row.id, Cached { key, predicted: h, measured: Some(h) });
                self.heights.mark_refined(ix - HEAD);
            }
        }
        if !self.heights.dirty {
            self.heights.map.borrow_mut().set(ix, h);
        }
    }

    fn measured_item_height(&self, ix: usize, cx: &App) -> Option<f64> {
        let count = self.model.display.len() + HEAD + 1;
        let fresh_bounds_height =
            || (!self.heights.bounds_stale).then(|| self.list.bounds_for_item(ix).map(|b| f64::from(f32::from(b.size.height)))).flatten();
        if ix == 0 {
            return self.heights.edges.0.or_else(fresh_bounds_height);
        }
        if ix + 1 == count {
            return self.heights.edges.1.or_else(fresh_bounds_height);
        }
        let d = self.model.display.get(ix.checked_sub(HEAD)?)?;
        if d.leaving {
            return Some(0.);
        }
        let (key, _) = self.row_key(d.row.id, d.row.depth, cx)?;
        if let Some(h) = self.heights.rows.get(&d.row.id).filter(|c| c.key == key).and_then(|c| c.measured) {
            return Some(h);
        }
        if self.anims.t(d.row.id, Channel::Enter).is_none_or(|t| t >= 1.) {
            if let Some(h) = fresh_bounds_height() {
                return Some(h);
            }
        }
        None
    }

    pub(super) fn premeasure_above_viewport(&mut self, viewport_w: f32, window: &mut Window, cx: &mut Context<Self>) {
        if self.heights.dirty
            || self.heights.map.borrow().is_frozen()
            || viewport_w <= 0.
            || cx.has_active_drag()
            || self.is_scroll_active()
        {
            return;
        }
        const ABOVE_PREMEASURE: usize = 16;
        let top_ix = self.list.logical_scroll_top().item_ix.min(self.model.display.len() + HEAD);
        let start_ix = top_ix.saturating_sub(ABOVE_PREMEASURE);
        for ix in (start_ix..top_ix).rev() {
            if self.measured_item_height(ix, cx).is_none() {
                self.measure_item_layout(ix, Some(viewport_w), window, cx);
            }
        }
    }

    fn default_footer_height(&self, window: &Window, cx: &App) -> f64 {
        if self.compact_capture {
            return 16.;
        }
        let list_h = f32::from(self.list.viewport_bounds().size.height);
        let viewport_h = if list_h > 0. { list_h } else { f32::from(window.viewport_size().height) };
        let typewriter = self.config.read(cx).config().typewriter_mode;
        f64::from(super::footer::footer_min_height(viewport_h, self.model.display.is_empty(), typewriter))
    }

    fn measured_or_predicted_height(&mut self, ix: usize, window: &Window, cx: &App) -> f64 {
        if let Some(h) = self.measured_item_height(ix, cx) {
            return h;
        }
        if ix == 0 {
            let has_header =
                (self.model.rows.is_empty() && !self.model.query.is_empty()) || (self.model.zoom == ROOT && self.root_title.is_some());
            return self.heights.header_height(self.model.zoom, has_header);
        }
        if ix >= self.model.display.len() + HEAD {
            return self.heights.edges.1.unwrap_or_else(|| self.default_footer_height(window, cx));
        }
        let spacing = self.config.read(cx).config().line_spacing;
        let row_ix = ix - HEAD;
        let h = self.row_height(row_ix, spacing, window, cx);
        if !self.heights.dirty {
            self.heights.map.borrow_mut().set(ix, h);
            self.heights.mark_refined(row_ix);
        }
        h
    }

    fn exact_or_predicted_height(&mut self, ix: usize, window: &Window, cx: &App) -> f64 {
        self.measured_or_predicted_height(ix, window, cx)
    }

    fn is_at_bottom_anchor(&mut self, top: ListOffset, count: usize, viewport_h: f64, window: &Window, cx: &App) -> bool {
        if top.item_ix >= count {
            return true;
        }
        if let Some(map) = self.heights.current_map(self.model.zoom) {
            let approx_below = map.sums.total() - map.sums.prefix(top.item_ix) - f64::from(top.offset_in_item).max(0.);
            if approx_below > viewport_h + 512.0 && count.saturating_sub(top.item_ix) > 96 {
                return false;
            }
        }
        let mut avail = 0.0_f64;
        let into = f64::from(top.offset_in_item).max(0.);
        for ix in top.item_ix..count {
            let h = self.exact_or_predicted_height(ix, window, cx);
            avail += if ix == top.item_ix { (h - into).max(0.) } else { h };
            if avail > viewport_h + 1e-2 {
                return false;
            }
        }
        true
    }

    /// True when `delta` can move from the current scroll anchor without hitting an
    /// already-reached top or bottom boundary.
    pub(super) fn can_scroll_delta(&mut self, delta: Pixels, window: &Window, cx: &App) -> bool {
        let viewport_h = f64::from(self.list.viewport_bounds().size.height);
        if self.heights.map.borrow().is_frozen() || viewport_h <= 0. || delta == Pixels::ZERO {
            return false;
        }
        let top = self.list.logical_scroll_top();
        let count = self.model.display.len() + HEAD + 1;
        if delta < Pixels::ZERO {
            return top.item_ix > 0 || top.offset_in_item > Pixels::ZERO;
        }
        !self.is_at_bottom_anchor(top, count, viewport_h, window, cx)
    }

    /// Scroll by `delta` pixels, using measured or text-predicted row heights when crossing
    /// row boundaries in either direction so scrolling never jumps against coarse estimates.
    pub(super) fn scroll_by_pixels(&mut self, delta: Pixels, window: &Window, cx: &App) -> bool {
        let viewport_h = f64::from(self.list.viewport_bounds().size.height);
        if self.heights.map.borrow().is_frozen() || viewport_h <= 0. {
            return false;
        }
        if delta == Pixels::ZERO {
            return true;
        }
        const MAX_ON_DEMAND: usize = 256;
        let top = self.list.logical_scroll_top();
        let count = self.model.display.len() + HEAD + 1;
        if delta < Pixels::ZERO {
            let mut remaining = f64::from(-delta);
            if top.item_ix >= count {
                // `scroll_to_end()` leaves a past-the-end sentinel before layout resolves it:
                // walk back `viewport_h + remaining` from the bottom using real/predicted heights.
                let total_back = viewport_h + remaining;
                let mut back_sum = 0.0_f64;
                let mut ix = count;
                let mut steps = 0usize;
                while ix > 0 && steps < MAX_ON_DEMAND {
                    ix -= 1;
                    let h = self.exact_or_predicted_height(ix, window, cx);
                    back_sum += h;
                    steps += 1;
                    if back_sum >= total_back {
                        let next_into = (back_sum - total_back).max(0.);
                        self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(next_into as f32) });
                        return ix > 0 || next_into > 0.;
                    }
                }
                if ix == 0 {
                    self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: Pixels::ZERO });
                    return false;
                }
                let Some(map) = self.heights.current_map(self.model.zoom) else { return false };
                let target = (map.sums.prefix(ix) - (total_back - back_sum)).max(0.);
                scroll_list_to(&map, &self.list, target);
                return target > 0.;
            }
            let mut ix = top.item_ix;
            let into = f64::from(top.offset_in_item).max(0.);
            if ix == 0 && into <= 0. {
                return false;
            }
            if remaining <= into {
                let next_into = (into - remaining).max(0.);
                self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(next_into as f32) });
                return ix > 0 || next_into > 0.;
            }
            remaining -= into;
            let mut measured = 0usize;
            while ix > 0 && measured < MAX_ON_DEMAND {
                ix -= 1;
                let h = self.exact_or_predicted_height(ix, window, cx);
                measured += 1;
                if h >= remaining {
                    let next_into = (h - remaining).max(0.);
                    self.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: px(next_into as f32) });
                    return ix > 0 || next_into > 0.;
                }
                remaining -= h;
            }
            if ix == 0 {
                self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: Pixels::ZERO });
                return false;
            }
            let Some(map) = self.heights.current_map(self.model.zoom) else { return false };
            let target = (map.sums.prefix(ix) - remaining).max(0.);
            scroll_list_to(&map, &self.list, target);
            return target > 0.;
        }

        if self.is_at_bottom_anchor(top, count, viewport_h, window, cx) {
            return false;
        }
        let mut ix = top.item_ix;
        let mut into = f64::from(top.offset_in_item).max(0.);
        let mut remaining = f64::from(delta);
        let mut steps = 0usize;
        while ix < count && steps < MAX_ON_DEMAND {
            let h = self.exact_or_predicted_height(ix, window, cx);
            steps += 1;
            if into + remaining < h {
                let next = ListOffset { item_ix: ix, offset_in_item: px((into + remaining) as f32) };
                if self.is_at_bottom_anchor(next, count, viewport_h, window, cx) {
                    self.list.scroll_to_end();
                    return false;
                }
                self.list.scroll_to(next);
                return true;
            }
            remaining -= h - into;
            ix += 1;
            into = 0.;
        }
        if ix >= count {
            self.list.scroll_to_end();
            return false;
        }
        let Some(map) = self.heights.current_map(self.model.zoom) else { return false };
        let target = map.sums.prefix(ix) + remaining;
        let max = map.max_scroll(viewport_h);
        if target >= max {
            self.list.scroll_to_end();
            return false;
        }
        scroll_list_to(&map, &self.list, target);
        true
    }

    /// Recompute only the display rows whose source node was edited, updating the height map in
    /// place so unrelated rows and the scroll position are untouched.
    fn refresh_dirty_rows(&mut self, spacing: LineSpacing, window: &Window, cx: &App) {
        let sources = std::mem::take(&mut self.heights.dirty_sources);
        let mut hits = Vec::new();
        {
            let tree = &self.session.read(cx).ws.tree;
            for &src in &sources {
                hits.extend(self.model.resolve_display_index_in(src, tree));
                hits.extend(tree.mirrors_of(src).into_iter().filter_map(|id| self.model.resolve_display_index_in(id, tree)));
            }
            hits.extend(
                self.model
                    .virtual_rows
                    .iter()
                    .filter(|&&id| sources.contains(&tree.source(id)))
                    .filter_map(|&id| self.model.resolve_display_index_in(id, tree)),
            );
            if tree.has_inline_queries() {
                for qid in tree.inline_query_sources() {
                    if tree.kind(qid) != BlockKind::Code {
                        hits.extend(self.model.resolve_display_index_in(qid, tree));
                    }
                    for m in tree.mirrors_of(qid) {
                        if tree.kind(m) != BlockKind::Code {
                            hits.extend(self.model.resolve_display_index_in(m, tree));
                        }
                    }
                    for &vid in &self.model.virtual_rows {
                        if tree.source(vid) == qid && tree.kind(vid) != BlockKind::Code {
                            hits.extend(self.model.resolve_display_index_in(vid, tree));
                        }
                    }
                }
            }
        }
        for n in 0..hits.len() {
            hits.extend(summarizing_rows(&self.model.display, hits[n]));
        }
        hits.sort_unstable();
        hits.dedup();
        for ix in hits {
            let h = self.row_height(ix, spacing, window, cx);
            self.heights.map.borrow_mut().set(ix + HEAD, h);
            self.heights.mark_refined(ix);
        }
    }

    /// Record real layout, reporting any correction to the drawn height map.
    fn measure_drawn_items(&mut self, cx: &App) -> bool {
        let mut corrected = false;
        let count = self.model.display.len() + HEAD + 1;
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
                let d = self.model.display[ix - HEAD];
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
                self.heights.mark_refined(ix - HEAD);
            }
            let mut map = self.heights.map.borrow_mut();
            if map.is_frozen() || (map.sums.get(ix) - h).abs() >= 0.5 {
                map.set(ix, h);
                corrected = true;
            }
            ix += 1;
        }
        corrected
    }

    pub(super) fn row_key(&self, id: NodeId, depth: u16, cx: &App) -> Option<(RowKey, Option<(f32, f32)>)> {
        let (mut key, image_box, empty_img_editing, empty_note_editing, maybe_query) = {
            let s = self.session.read(cx);
            let tree = &s.ws.tree;
            let _ = tree.get(id)?;
            let src = tree.content(id);
            let kind = src.kind;
            let image_box = if kind == BlockKind::Image && !src.image.is_empty() {
                self.row_image(id, cx).map(|(_, info)| Self::scaled_image_frame(info, self.heights.column, depth, &cx.theme().content))
            } else {
                None
            };
            let (row_text, row_note) = row_texts(self.edit.as_ref(), id, src);
            let key = RowKey::new(row_text, row_note, &src.image, image_box, kind, depth, self.heights.column);
            let empty_img_editing =
                image_box.is_some() && row_text.is_empty() && self.edit.as_ref().is_some_and(|e| e.target == super::Target::Text(id));
            let empty_note_editing = row_note.is_empty() && self.edit.as_ref().is_some_and(|e| e.target == super::Target::Note(id));
            let maybe_query = kind != BlockKind::Code && tree.has_inline_queries() && row_text.contains("{{");
            (key, image_box, empty_img_editing, empty_note_editing, maybe_query)
        };
        let inline_q = maybe_query.then(|| self.inline_query_metrics(id, cx)).flatten();
        let marks = self.row_marks(id, cx);
        // Only the room it takes moves text, not the numbers in it.
        let summary = self
            .row_summary(id, depth, cx)
            .map(|count| MarkLayout { text_width: f32::MAX, ..Default::default() }.with_summary(count, &cx.theme()).summary.to_bits());
        if inline_q.is_some() || empty_img_editing || empty_note_editing || marks.present() || summary.is_some() {
            use std::hash::{Hash as _, Hasher as _};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            if let Some(m) = inline_q {
                (1u8, m.expanded, m.result_count, m.has_more).hash(&mut h);
            }
            (empty_img_editing, empty_note_editing, marks.template.is_some(), marks.references, marks.mirror_source.is_some(), summary)
                .hash(&mut h);
            key = key.with_extra(h.finish());
        }
        Some((key, image_box))
    }

    fn row_height(&mut self, ix: usize, spacing: LineSpacing, window: &Window, cx: &App) -> f64 {
        let d = self.model.display[ix];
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

    pub(super) fn predict_row_height(
        &mut self,
        id: NodeId,
        depth: u16,
        image_box: Option<(f32, f32)>,
        spacing: LineSpacing,
        window: &Window,
        cx: &App,
    ) -> f64 {
        let theme = cx.theme();
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);
        let editing_text = self.edit.as_ref().is_some_and(|e| e.target == super::Target::Text(id));
        let editing_note = self.edit.as_ref().is_some_and(|e| e.target == super::Target::Note(id));
        let (mut h, query) = {
            let tree = &self.session.read(cx).ws.tree;
            let src = tree.content(id);
            let kind = src.kind;
            let (font_size, line_h, top_pad) = row_metrics_with(kind, spacing, &theme.content);
            let bottom_pad = 3.0 + spacing.extra_row_pad();
            let code = kind == BlockKind::Code;
            let width = row_text_width(self.heights.column, depth, kind, &theme.content);
            let query = tree.is_inline_query(id).then(|| self.inline_query_metrics(id, cx)).flatten();
            let (_, _, marks) = self.row_layout(id, depth, width, &theme, line_h, image_box.is_some() || query.is_some(), cx);
            let (row_text, row_note) = row_texts(self.edit.as_ref(), id, src);
            let body_h = if let Some((_, img_h)) = image_box {
                let caption_h = if row_text.is_empty() && !editing_text {
                    0.
                } else {
                    self.heights.predict_content_height(
                        row_text,
                        false,
                        marks.text_width,
                        theme.content.note.size,
                        note_line_h,
                        false,
                        false,
                        &theme,
                        window,
                    )
                };
                img_h + 6. + caption_h
            } else if query.is_some() {
                query_chip_height(line_h, note_line_h)
            } else {
                let heading = matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3);
                self.heights.predict_content_height(row_text, code, marks.text_width, font_size, line_h, heading, heading, &theme, window)
            };
            let mut h = top_pad + bottom_pad + marks.body_height(body_h, line_h);
            if code {
                h += 8.;
            }
            if !row_note.is_empty() || editing_note {
                h += 2.
                    + self.heights.predict_content_height(
                        row_note,
                        false,
                        width,
                        theme.content.note.size,
                        note_line_h,
                        false,
                        false,
                        &theme,
                        window,
                    );
            }
            (h, query)
        };
        if let Some(m) = query {
            h += Self::inline_query_extra_height(m, note_line_h);
        }
        f64::from(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::INDENT;

    #[test]
    fn margin_template_index_keeps_first_match_and_rebuilds_on_settings_changes() {
        use flowie_core::TemplateEntry;
        let (a, b) = (NodeId::random(), NodeId::random());
        let mut h = Heights::default();
        let mut entries = vec![TemplateEntry::new(ROOT), TemplateEntry::new(a), TemplateEntry::new(a)];
        assert_eq!(h.template_slot(ROOT, &entries), None);
        assert_eq!(h.template_slot(a, &entries), Some(1));
        entries.push(TemplateEntry::new(b));
        h.sync_template_slots(&entries);
        assert!(h.dirty_sources.contains(&b));
        assert_eq!(h.template_slot(b, &entries), Some(3));
        h.dirty_sources.clear();
        entries[1] = TemplateEntry::with_meta(a, "Rename", &"W".repeat(40));
        h.sync_template_slots(&entries);
        assert_eq!(h.template_slot(a, &entries), Some(1));
        assert!(h.dirty_sources.is_empty());
        drop(entries.drain(1..3));
        h.sync_template_slots(&entries);
        assert_eq!(h.template_slot(a, &entries), None);
        assert_eq!(h.template_slot(b, &entries), Some(1));
        assert!(h.dirty_sources.contains(&a));
        h.sync_template_slots(&[]);
        assert_eq!(h.template_slot(b, &[]), None);
    }

    #[gpui::test]
    fn margin_marks_track_templates_and_mirrored_references_across_session_events(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use crate::services::config_store::ConfigStore;
        use crate::services::session::{DocumentSession, SessionEvent};
        use flowie_core::TemplateEntry;
        use flowie_doc::Workspace;
        use gpui::AppContext as _;

        let mut tree = Tree::new();
        let source = tree.create_at(ROOT, 0, "Tagged");
        tree.set_note(
            source,
            "The note keeps the full width of the row.
备注。",
        );
        let mirror = tree.create_mirror(source, ROOT, 1).unwrap();
        for i in 0..12 {
            tree.create_at(ROOT, i + 2, &format!("[Tagged](flowie:{source})"));
        }
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        let read = |cx: &mut gpui::TestAppContext, id| {
            page.read_with(cx, |p, cx| {
                let marks = p.row_marks(id, cx);
                (marks.template, marks.references, p.row_key(id, 0, cx).unwrap().0)
            })
        };
        let no_template = read(cx, source);
        assert_eq!((no_template.0, no_template.1), (None, 12));
        session.update(cx, |s, cx| s.set_template_meta(source, "Title", &"W".repeat(40), cx));
        cx.run_until_parked();
        let tagged = read(cx, mirror);
        assert_eq!((tagged.0, tagged.1), (Some(0), 12));
        assert!(read(cx, source).2 != no_template.2);
        session.update(cx, |s, cx| {
            // Synced preferences can move an existing slot even if its label does not change.
            s.templates = vec![TemplateEntry::new(ROOT), TemplateEntry::new(source)];
            cx.emit(SessionEvent::TemplatesChanged);
        });
        cx.run_until_parked();
        assert_eq!(read(cx, mirror).0, Some(1));
        session.update(cx, |s, cx| {
            s.templates.clear();
            cx.emit(SessionEvent::WorkspaceReset);
        });
        cx.run_until_parked();
        assert_eq!(read(cx, mirror).0, None);
        assert!(read(cx, source).2 == no_template.2);
        session.update(cx, |s, _| {
            s.ws.tree.create_at(ROOT, 14, &format!("[Tagged](flowie:{source})"));
        });
        assert_eq!(read(cx, mirror).1, 13);
        assert!(read(cx, source).2 != no_template.2);
    }

    /// A cold page has a complete offset map immediately. Settling, folding and editing a
    /// mirrored row must all retain the association between a display occurrence and its height.
    #[gpui::test]
    fn provisional_heights_settle_and_follow_the_display_splice(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use crate::services::config_store::ConfigStore;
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
            assert_eq!(p.heights.map.borrow().sums.len(), p.model.display.len() + HEAD + 1);
            assert!(p.heights.refined_count < p.model.display.len());
            assert!(p.heights.cached_height(last, 0).is_none());
            while p.heights.refined_count < p.model.display.len() {
                let before = p.heights.refined_count;
                p.sync_heights(600., w, cx);
                assert!(p.heights.refined_count > before);
            }
            let height = |p: &NodePage, id| p.heights.map.borrow().sums.get(p.model.display_index(id).unwrap() + HEAD);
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
            assert_eq!(p.model.row_index(child), None);
            assert_eq!(p.model.row_index(mirror).map(|i| p.model.rows[i].id), Some(mirror));
            p.anims.clear();
            p.tick(cx);
            assert_eq!(p.list.logical_scroll_top().item_ix, p.list_item(folder).unwrap());
            assert_eq!(height(p, last), short);
            assert_eq!(p.heights.map.borrow().sums.len(), p.model.display.len() + HEAD + 1);
        })
        .unwrap();
    }

    #[test]
    fn zoom_change_invalidates_cached_header_height() {
        let mut h = Heights::default();
        let page_a = NodeId::random();
        let page_b = NodeId::random();

        assert!(h.sync_zoom(page_a, false));
        assert_eq!(h.header_height(page_a, false), 54.);
        h.edges = (Some(88.), Some(260.));
        assert_eq!(h.header_height(page_a, false), 88.);
        assert!(!h.sync_zoom(page_a, false));
        assert_eq!(h.header_height(page_a, false), 88.);

        assert!(h.sync_zoom(ROOT, false));
        assert_eq!(h.edges, (None, None));
        assert!(h.dirty);
        assert_eq!(h.header_height(ROOT, false), 8.);

        h.edges.0 = Some(8.);
        assert!(h.sync_zoom(page_b, false));
        assert_eq!(h.edges, (None, None));
        assert_eq!(h.header_height(page_b, false), 54.);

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

        let mut h = Heights::default();
        let dummy = || Cached { key: RowKey::new("", "", "", None, BlockKind::Bullet, 0, 600.), predicted: 30., measured: Some(30.) };
        for id in [live_a, live_b, deleted, v_live, v_stale] {
            h.rows.insert(id, dummy());
        }
        for _ in 0..300 {
            h.rows.insert(NodeId::random(), dummy());
        }

        h.prune(&tree, 3, &[v_live]);

        assert!(h.rows.contains_key(&live_a));
        assert!(h.rows.contains_key(&live_b));
        assert!(h.rows.contains_key(&v_live));
        assert!(!h.rows.contains_key(&deleted));
        assert!(!h.rows.contains_key(&v_stale));
        assert_eq!(h.rows.len(), 3);
    }

    #[test]
    fn outline_marker_width_is_reserved_at_all_content_sizes() {
        let small = ContentMetrics::from_base(12.);
        let default = ContentMetrics::from_base(15.);
        let large = ContentMetrics::from_base(24.);
        assert_eq!(outline_marker_width(&default), 18.);
        for metrics in [&small, &default, &large] {
            let w = row_text_width(360., 2, BlockKind::Bullet, metrics);
            assert_eq!(w + outline_marker_width(metrics) + OUTLINE_MARKER_GAP + 2. * PAD_X + 2. * INDENT, 360.);
        }
        assert!(row_text_width(360., 2, BlockKind::Todo, &large) < row_text_width(360., 2, BlockKind::Todo, &small));
    }

    #[test]
    fn tight_columns_recover_date_width_and_keep_the_drop_grid_in_sync() {
        for size in flowie_ui::ui::theme::CONTENT_SIZES {
            let content = ContentMetrics::from_base(f32::from(size));
            for column in [320., 340., 360., 390., 960.] {
                let grid = OutlineGrid::new(column, &content);
                let pitch = grid.left(1) - grid.left(0);
                assert!((18.0..=INDENT).contains(&pitch));
                if size <= 15 || column >= 360. {
                    assert_eq!(pitch, INDENT);
                }
                for depth in 0..=6 {
                    let x = grid.left(depth);
                    let width = row_text_width(column, depth, BlockKind::Todo, &content);
                    assert_eq!(x + outline_marker_width(&content) + OUTLINE_MARKER_GAP + width + PAD_X, column);
                    assert!(width >= content.len(85.), "ISO date at {size}px, column {column}, depth {depth}");
                    assert_eq!(grid.drop_depth(x), depth);
                    assert_eq!(grid.drop_depth(x + outline_marker_width(&content) * 0.5), depth);
                    assert_eq!(grid.drop_depth(grid.left(depth + 1) - 0.5), depth);
                }
            }
        }
    }

    #[test]
    fn deep_rows_keep_a_minimum_text_width() {
        let deep_w = row_text_width(300., 30, BlockKind::Bullet, &ContentMetrics::from_base(15.));
        assert!(deep_w >= MIN_TEXT_WIDTH);
        assert!(row_text_width(100., 0, BlockKind::Code, &ContentMetrics::from_base(15.)) >= MIN_TEXT_WIDTH);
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

    #[gpui::test]
    fn offscreen_backlink_first_link_grows_the_map_before_reveal(cx: &mut gpui::TestAppContext) {
        check_offscreen_backlink_edit(cx, false);
    }

    #[gpui::test]
    fn offscreen_backlink_last_link_shrinks_the_map_before_reveal(cx: &mut gpui::TestAppContext) {
        check_offscreen_backlink_edit(cx, true);
    }

    fn check_offscreen_backlink_edit(cx: &mut gpui::TestAppContext, initially_linked: bool) {
        use super::super::Target;
        use crate::config::AppConfig;
        use crate::services::config_store::ConfigStore;
        use crate::services::session::DocumentSession;
        use flowie_doc::Workspace;
        use flowie_ui::config::ContentWidth;
        use gpui::{size, AppContext as _};

        // 960 - two insets - marker and gap - 23 indents = 344. A first
        // reference leaves only 288, so the 20px rail must move below A.
        let mut tree = Tree::new();
        let mut a = ROOT;
        for _ in 0..=23 {
            a = tree.create_at(a, 0, "A");
        }
        for i in 1..=160 {
            tree.create_at(ROOT, i, "filler");
        }
        let link = format!("B [A](flowie:{a})");
        let (old, new, before, after) = if initially_linked { (link.as_str(), "B", 52., 30.) } else { ("B", link.as_str(), 30., 52.) };
        let b = tree.create_at(ROOT, 161, old);
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.content_width = ContentWidth::Medium;
        cfg.line_spacing = LineSpacing::Normal;
        cfg.sidebar_open = false;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        cx.simulate_resize(size(px(1280.), px(800.)));
        cx.run_until_parked();

        let ix = page.read_with(cx, |p, _| p.list_item(a).unwrap());
        let show_a = |p: &mut NodePage, cx: &mut Context<NodePage>| {
            p.list.scroll_to(ListOffset { item_ix: ix - 1, offset_in_item: px(0.) });
            cx.notify();
        };
        page.update(cx, show_a);
        cx.run_until_parked();
        let drawn = |p: &NodePage| f64::from(f32::from(p.list.bounds_for_item(ix).unwrap().size.height));
        let old_key = page.read_with(cx, |p, cx| {
            assert_eq!((p.heights.column, cx.theme().content.body.size, cx.theme().ui_scale), (960., 15., 1.));
            assert_eq!(p.model.display[ix - HEAD].row.depth, 23);
            assert!(p.row_on_screen(a));
            assert_eq!(drawn(p), before);
            p.row_key(a, 23, cx).unwrap().0
        });

        page.update(cx, |p, cx| {
            p.list.scroll_to_end();
            cx.notify();
        });
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(b), old.len(), window, cx));
        cx.run_until_parked();
        page.update(cx, |p, cx| {
            assert!(p.row_on_screen(b) && !p.row_on_screen(a));
            assert!(p.list.logical_scroll_top().item_ix > ix + 96);
            assert!(p.heights.refined[ix - HEAD]);
            assert_eq!(p.heights.rows[&a].key, old_key);
            assert_eq!(p.heights.map.borrow().sums.get(ix), before);
            p.replace_edit_text(1..old.len(), &new[1..], false, cx);
        });
        cx.run_until_parked();

        // Capture all three before mounting A can correct the cached height.
        // Do not dirty A, refresh the page or call a measuring layout here.
        let (saved, current_key) = page.read_with(cx, |p, cx| {
            assert!(p.row_on_screen(b) && !p.row_on_screen(a));
            let tree = &session.read(cx).ws.tree;
            assert_eq!(tree.node(b).text, new);
            assert_eq!(tree.link_count(a), usize::from(!initially_linked));
            let current = p.row_key(a, 23, cx).unwrap().0;
            assert_ne!(current, old_key);
            let cached = &p.heights.rows[&a];
            let mapped = p.heights.map.borrow().sums.get(ix);
            ((mapped, cached.measured.unwrap_or(cached.predicted), cached.key), current)
        });
        page.update_in(cx, |p, window, cx| {
            assert_eq!(p.predict_row_height(a, 23, None, LineSpacing::Normal, window, cx), after);
            p.set_edit_only(None, cx);
            show_a(p, cx);
        });
        cx.run_until_parked();
        page.read_with(cx, |p, cx| {
            assert!(p.row_on_screen(a));
            assert_eq!(drawn(p), after);
            assert_eq!(p.row_key(a, 23, cx).unwrap().0, current_key);
            assert_eq!(saved, (after, after, current_key), "offscreen map, cached height and key must match the newly drawn row");
        });
    }

    #[test]
    fn offscreen_backlink_only_dirty_net_destinations_of_real_links() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "A");
        let b = tree.create_at(ROOT, 1, "B");
        let c = tree.create_at(ROOT, 2, "C");
        drop(tree.take_journal());
        let changed = |tree: &mut Tree| {
            let changes = tree.take_journal();
            let mut h = Heights::default();
            h.invalidate_backlinks(tree, &changes);
            assert!(!h.dirty);
            h.dirty_sources
        };
        let link = format!("[A](flowie:{a})");
        tree.set_text(b, "plain text");
        assert!(changed(&mut tree).is_empty());
        tree.set_text(b, &format!("`{link}`"));
        assert!(changed(&mut tree).is_empty());
        tree.set_text(b, &format!("{link} {link}"));
        assert_eq!(changed(&mut tree), [a]);
        tree.set_text(b, &link);
        assert!(changed(&mut tree).is_empty());
        tree.set_note(b, &link);
        assert!(changed(&mut tree).is_empty());
        tree.set_text(b, "B");
        assert!(changed(&mut tree).is_empty());

        // Move the only occurrence across fields, then across records.
        tree.set_note(b, "");
        tree.set_text(b, &link);
        assert!(changed(&mut tree).is_empty());
        tree.set_text(b, "B");
        tree.set_note(c, &link);
        assert!(changed(&mut tree).is_empty());
        tree.set_note(c, "");
        assert_eq!(changed(&mut tree), [a]);
    }

    #[gpui::test]
    fn offscreen_backlink_note_undo_and_redo_update_every_occurrence(cx: &mut gpui::TestAppContext) {
        use super::super::Target;
        use crate::command_schema::CommandId;
        use crate::config::AppConfig;
        use crate::page::Page;
        use crate::services::config_store::ConfigStore;
        use crate::services::session::DocumentSession;
        use flowie_doc::Workspace;
        use gpui::{size, AppContext as _};

        let mut tree = Tree::new();
        let mut branch = ROOT;
        for _ in 0..=21 {
            branch = tree.create_at(branch, 0, "branch");
        }
        let folder = tree.create_at(branch, 0, "folder");
        let a = tree.create_at(folder, 0, "A");
        let mirror = tree.create_mirror(a, folder, 1).unwrap();
        let projected = flowie_core::tree::virtual_id(tree.create_mirror(folder, branch, 1).unwrap(), a);
        for i in 1..=160 {
            tree.create_at(ROOT, i, "filler");
        }
        let b = tree.create_at(ROOT, 161, "B");
        let editor = tree.create_mirror(b, ROOT, 162).unwrap();
        drop(tree.take_journal());
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        cx.simulate_resize(size(px(1280.), px(800.)));
        cx.run_until_parked();
        // At depth 23 only 344px remain. Both the source path and the
        // reference count need a second line, but can share that line.
        // Mount the rows before and after, never during the offscreen edits.
        let drawn = |cx: &mut gpui::VisualTestContext| {
            page.update(cx, |p, cx| {
                let ix = p.list_item(a).unwrap();
                p.list.scroll_to(ListOffset { item_ix: ix - 1, offset_in_item: px(0.) });
                cx.notify();
            });
            cx.run_until_parked();
            page.read_with(cx, |p, cx| {
                assert_eq!(p.heights.column, 960.);
                assert_eq!(row_text_width(p.heights.column, 23, BlockKind::Bullet, &cx.theme().content), 344.);
                [a, mirror, projected].map(|id| {
                    assert!(p.row_on_screen(id));
                    f32::from(p.list.bounds_for_item(p.list_item(id).unwrap()).unwrap().size.height)
                })
            })
        };
        assert_eq!(drawn(cx), [30., 52., 30.]);
        page.update(cx, |p, cx| {
            p.list.scroll_to_end();
            cx.notify();
        });
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Note(editor), 0, window, cx));
        cx.run_until_parked();
        let verify = |cx: &mut gpui::VisualTestContext, linked: bool| {
            page.read_with(cx, |p, cx| {
                assert_eq!(session.read(cx).ws.tree.link_count(a), usize::from(linked));
                for id in [a, mirror, projected] {
                    assert!(!p.row_on_screen(id));
                    let ix = p.list_item(id).unwrap();
                    assert_eq!(p.model.display[ix - HEAD].row.depth, 23);
                    assert!(p.heights.refined[ix - HEAD]);
                    let marks = p.row_marks(id, cx);
                    assert_eq!(marks.mirror_source, (id == mirror).then_some(a));
                    assert_eq!(marks.references, usize::from(linked));
                    let expected = if linked || id == mirror { 52. } else { 30. };
                    assert_eq!(p.heights.map.borrow().sums.get(ix), expected, "offscreen {id} linked={linked}");
                    assert_eq!(p.heights.rows[&id].key, p.row_key(id, 23, cx).unwrap().0);
                }
            });
        };
        verify(cx, false);
        page.update(cx, |p, cx| p.replace_edit_text(0..0, &format!("[A](flowie:{a})"), false, cx));
        cx.run_until_parked();
        verify(cx, true);
        for (command, linked) in [("edit.undo", false), ("edit.redo", true)] {
            page.update_in(cx, |p, window, cx| {
                assert!(p.handle_command(&CommandId::new(command), &serde_json::json!({}), window, cx).unwrap());
            });
            cx.run_until_parked();
            verify(cx, linked);
        }
        assert_eq!(drawn(cx), [52., 52., 52.]);
    }
}
