//! Outline row rendering: bullets, checkboxes, numbers, fold chevrons, and ghost rows.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use flowie_core::{markup, search::OutlineCursor, BlockKind, NodeId, NodeIdSet, SearchRole, ROOT};
use gpui::{div, prelude::*, px, AnyElement, App, Context, MouseButton, MouseDownEvent, MouseMoveEvent, SharedString, Window};

use crate::page::{row_metrics_with, section_gap, OutlineGrid, PageEvent};
use flowie_ui::components::outline::rows::{QueryHit, QueryResultIntent, QueryResults};
use flowie_ui::components::outline::{
    disclosure_gap, fold_chevron_geometry, outline_checkbox_glyph_with_progress, outline_disclosure, outline_dot, outline_ghost_row,
    outline_hover_dot_glyph, outline_marker, outline_note_slot, outline_number_glyph, outline_query_chip, outline_row_content,
    outline_row_with_motion, outline_text_row, DragPreview, OutlineContentStyle, OutlineDisclosureProps, OutlineDotStyle,
    OutlineMarkerProps, OutlineRowProps, QueryPaginationIntent, QueryPaginationProps, QuerySourceProps,
};
use flowie_ui::i18n::t;
use flowie_ui::platform::prefers_reduced_motion;
use flowie_ui::ui::anim::{ease_in_out, Channel, MotionFrame, PRESET};
use flowie_ui::ui::theme::{ActiveTheme, Theme};

use super::popover::PopoverKind;
use super::{BlockSel, NodePage, Target, HEAD};

pub(super) const INLINE_QUERY_LIMIT: usize = 20;
const INLINE_QUERY_CACHE_CAP: usize = 64;

pub(super) fn query_chip_height(body_h: f32, note_h: f32) -> f32 {
    // One line of note text with the same 2px inset above and below.
    body_h.max(note_h.max(20.) + 4.)
}

pub(super) use flowie_ui::components::outline::MarkLayout;

/// Slots are keyed by source. Mirrors and projected rows get their own
/// width, but must still point at the same template and backlinks.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RowMarks {
    pub template: Option<usize>,
    pub references: usize,
    pub mirror_source: Option<NodeId>,
}

impl RowMarks {
    pub fn present(self) -> bool {
        self.template.is_some() || self.references > 0 || self.mirror_source.is_some()
    }

    pub fn layout(self, width: f32, theme: &Theme, line_h: f32, caption: bool) -> MarkLayout {
        MarkLayout::measure_with_source(
            self.template.is_some(),
            self.references,
            self.mirror_source.is_some(),
            width,
            theme,
            line_h,
            caption,
        )
    }
}

fn time_sensitive(expr: &str) -> bool {
    let lower = expr.to_ascii_lowercase();
    ["changed:", "today", "tomorrow", "yesterday"].iter().any(|part| lower.contains(*part))
}

fn query_hit_label(text: &str, note: &str) -> SharedString {
    // Match the first nonblank body line. A blank bullet can still be an
    // important hit: its note is searchable and may be its only content.
    for value in [text, note] {
        let plain = markup::plain_text_cow(value);
        if let Some(line) = plain.lines().find(|line| !line.trim().is_empty()) {
            return line.to_owned().into();
        }
    }
    t!("common.untitled").into()
}

/// Only the immediately preceding source on this page can carry over.
/// Different nodes with the same title must start separate runs.
fn query_source(
    previous: &mut Option<(NodeId, SharedString)>,
    parent: NodeId,
    resolve: impl FnOnce(NodeId) -> String,
) -> (SharedString, bool) {
    if let Some((_, label)) = previous.as_ref().filter(|(id, _)| *id == parent) {
        return (label.clone(), true);
    }
    let label: SharedString = resolve(parent).into();
    *previous = Some((parent, label.clone()));
    (label, false)
}

/// GPUI keeps both delayed and visible tips with their original source bounds.
/// Retire only the tip owner when its projection moves or changes, even if
/// the pointer never moved. Never hash the (possibly very long) source text.
struct QueryTipScope(DefaultHasher);

impl QueryTipScope {
    fn new(tree: &flowie_core::Tree, viewport: (u64, u64), page: usize, width: f32, line_h: f32, scale: f32) -> Self {
        let mut state = DefaultHasher::new();
        (tree.instance_id(), tree.revision(), flowie_ui::i18n::active(), viewport, page).hash(&mut state);
        (width.to_bits(), line_h.to_bits(), scale.to_bits()).hash(&mut state);
        Self(state)
    }

    fn owner(&self, hit: NodeId, parent: NodeId, slot: usize, continued: bool) -> u64 {
        let mut state = self.0.clone();
        (hit, parent, slot, continued).hash(&mut state);
        state.finish()
    }
}

/// Non-dot mirrors keep their own marker and show a secondary mirror ring
/// in the gap instead of replacing the checkbox, number, or paragraph slot.
fn shows_side_mirror(kind: BlockKind, is_mirror: bool) -> bool {
    is_mirror && matches!(kind, BlockKind::Todo | BlockKind::Numbered | BlockKind::Paragraph)
}

fn dot_style_for_kind(kind: BlockKind, folded: bool, mirror: bool, completed: bool, active: bool) -> OutlineDotStyle {
    let size = match kind {
        BlockKind::H1 => 9.,
        BlockKind::H2 => 8.,
        BlockKind::H3 => 7.,
        _ => 6.,
    };
    OutlineDotStyle {
        size,
        primary_ink: matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3),
        folded,
        mirror,
        completed,
        active,
        hover_only: kind == BlockKind::Quote && !folded && !mirror,
    }
}

fn row_content_style(kind: BlockKind, font_size: f32, line_h: f32) -> OutlineContentStyle {
    let heading = matches!(kind, BlockKind::H1 | BlockKind::H2 | BlockKind::H3);
    OutlineContentStyle {
        font_size,
        line_h,
        bold: heading,
        heading,
        quote_bar: kind == BlockKind::Quote,
        code_surface: kind == BlockKind::Code,
    }
}

/// The visible branch leading to the current insertion point or block head.
/// Work exclusively in display order: a mirror and its source can both be
/// visible, and filtering can hide intermediate rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReadingThread {
    start: usize,
    end: usize,
    level: u16,
}

impl ReadingThread {
    fn at(rows: &[flowie_core::DisplayRow], end: usize) -> Option<Self> {
        let head = rows.get(end)?;
        if head.leaving {
            return None;
        }
        let level = head.row.depth.checked_sub(1)?;
        // Styling must not build a whole-outline index or scan an arbitrarily
        // long sibling list. Only the painted neighborhood needs a thread.
        let from = end.saturating_sub(128);
        let mut start = from;
        for i in (from..end).rev() {
            let row = rows[i];
            if !row.leaving && row.row.depth <= level {
                if row.row.depth != level {
                    return None;
                }
                start = i;
                break;
            }
        }
        Some(Self { start, end, level })
    }
}

#[derive(Default)]
pub(super) struct InlineQueryCache {
    entries: HashMap<(NodeId, String), InlineQueryMemo>,
    pub(super) full_scans: u64,
}

impl InlineQueryCache {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }
}

struct InlineQueryMemo {
    tree_id: u64,
    structure_rev: u64,
    content_rev: u64,
    hide_completed: bool,
    // Only expressions independent of time, imports and template preferences
    // can return on a revision hit before parsing their terms.
    static_visibility: Option<bool>,
    time_bucket: i64,
    unread: Vec<NodeId>,
    templates: Vec<NodeId>,
    all_matches: Rc<Vec<NodeId>>,
    match_set: std::cell::OnceCell<NodeIdSet>,
}

impl InlineQueryMemo {
    fn contains_match(&self, id: NodeId) -> bool {
        if self.all_matches.len() <= 64 {
            return self.all_matches.contains(&id);
        }
        self.match_set.get_or_init(|| self.all_matches.iter().copied().collect()).contains(&id)
    }
}

fn is_inline_query_candidate(tree: &flowie_core::Tree, query_row: NodeId, self_src: NodeId, nid: NodeId, hide_completed: bool) -> bool {
    if nid == ROOT || !tree.contains(nid) {
        return false;
    }
    if tree.is_inline_query(nid) {
        return false;
    }
    let mut cur = nid;
    while cur != ROOT {
        let node = tree.node(cur);
        if cur == query_row || cur == self_src || node.mirror != ROOT {
            return false;
        }
        if hide_completed && node.completed {
            return false;
        }
        cur = node.parent;
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct InlineQueryMetrics {
    pub expanded: bool,
    pub result_count: usize,
    pub has_more: bool,
}

/// Only what a checkbox click depends on. Unrelated edits need not cancel it.
#[derive(Clone, Copy)]
struct PaintedRow {
    tree_id: u64,
    row: NodeId,
    source: NodeId,
    completed: bool,
}

pub struct InlineQueryPageView {
    pub all: Rc<Vec<NodeId>>,
    pub page: usize,
    pub page_count: usize,
    pub start: usize,
    pub end: usize,
}

impl NodePage {
    pub(super) fn eval_inline_query_all(&self, id: NodeId, expr: &str, cx: &App) -> Rc<Vec<NodeId>> {
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            return Rc::new(Vec::new());
        }
        let s = self.session.read(cx);
        let tree = &s.ws.tree;
        let tree_id = tree.instance_id();
        let structure_rev = tree.structure_rev();
        let content_rev = tree.content_rev();
        let key = (id, trimmed.to_string());
        if let Some(memo) = self.inline_query_cache.borrow().entries.get(&key) {
            if memo.static_visibility == Some(s.hide_completed)
                && memo.tree_id == tree_id
                && memo.structure_rev == structure_rev
                && memo.content_rev == content_rev
            {
                return Rc::clone(&memo.all_matches);
            }
        }
        let query = self.parse_query(trimmed, cx);
        if query.is_empty() {
            return Rc::new(Vec::new());
        }
        let hide_completed = s.hide_completed && !query.wants_completed();
        let self_src = tree.source(id);
        let now = flowie_core::tree::now_millis();
        let uses_time = time_sensitive(trimmed);
        let time_bucket = if uses_time { now / 15_000 } else { 0 };
        let unread = if query.needs_new() {
            let mut ids: Vec<NodeId> = s.unread_roots().into_iter().collect();
            ids.sort_by_key(|n| n.0);
            ids
        } else {
            Vec::new()
        };
        let templates = if query.needs_templates() { s.active_templates() } else { Vec::new() };

        let static_visibility = (!uses_time && !query.needs_new() && !query.needs_templates()).then_some(s.hide_completed);
        {
            let mut cache = self.inline_query_cache.borrow_mut();
            if let Some(memo) = cache.entries.get_mut(&key) {
                if memo.tree_id == tree_id
                    && memo.hide_completed == hide_completed
                    && memo.time_bucket == time_bucket
                    && memo.unread == unread
                    && memo.templates == templates
                {
                    memo.static_visibility = static_visibility;
                    if memo.structure_rev == structure_rev && memo.content_rev == content_rev {
                        return Rc::clone(&memo.all_matches);
                    }
                    if let Some(changed_ids) = tree.recent_records_since(memo.content_rev) {
                        let structure_changed = memo.structure_rev != structure_rev;
                        let mut seen = NodeIdSet::default();
                        let mut scratch = flowie_core::search::SearchScratch::default();
                        let mut invariant = true;
                        for nid in changed_ids {
                            if !seen.insert(nid) {
                                continue;
                            }
                            if !tree.contains(nid) {
                                if memo.contains_match(nid) {
                                    invariant = false;
                                    break;
                                }
                                continue;
                            }
                            if (structure_changed || hide_completed) && tree.has_children(nid) {
                                invariant = false;
                                break;
                            }
                            let was_in = memo.contains_match(nid);
                            let matches_now = is_inline_query_candidate(tree, id, self_src, nid, hide_completed)
                                && query.matches_with(tree.node(nid), now, &mut scratch);
                            if structure_changed {
                                if was_in || matches_now {
                                    invariant = false;
                                    break;
                                }
                            } else if was_in != matches_now {
                                invariant = false;
                                break;
                            }
                        }
                        if invariant {
                            memo.structure_rev = structure_rev;
                            memo.content_rev = content_rev;
                            return Rc::clone(&memo.all_matches);
                        }
                    }
                }
            }
        }

        let other_query_sources: Vec<NodeId> =
            tree.inline_query_sources().filter(|&qid| qid != self_src && qid != id && tree.node(qid).kind != BlockKind::Code).collect();
        let other_query_set: Option<NodeIdSet> = (other_query_sources.len() > 8).then(|| other_query_sources.iter().copied().collect());

        let mut cursor = OutlineCursor::below(ROOT);
        let mut scratch = flowie_core::search::SearchScratch::default();
        let mut matches = Vec::new();
        while let Some((nid, _)) = cursor.next(tree) {
            let node = tree.node(nid);
            if nid == id || nid == self_src {
                cursor.skip_children();
                continue;
            }
            if node.mirror != ROOT {
                cursor.skip_children();
                continue;
            }
            if hide_completed && node.completed {
                cursor.skip_children();
                continue;
            }
            if !other_query_sources.is_empty()
                && other_query_set.as_ref().map_or_else(|| other_query_sources.contains(&nid), |set| set.contains(&nid))
            {
                continue;
            }
            if query.matches_with(node, now, &mut scratch) {
                matches.push(nid);
            }
        }
        let all_matches = Rc::new(matches);

        let mut cache = self.inline_query_cache.borrow_mut();
        cache.full_scans += 1;
        if cache.entries.len() >= INLINE_QUERY_CACHE_CAP && !cache.entries.contains_key(&key) {
            cache.entries.clear();
        }
        cache.entries.insert(
            key,
            InlineQueryMemo {
                tree_id,
                structure_rev,
                content_rev,
                hide_completed,
                static_visibility,
                time_bucket,
                unread,
                templates,
                all_matches: Rc::clone(&all_matches),
                match_set: std::cell::OnceCell::new(),
            },
        );
        all_matches
    }

    #[cfg(test)]
    pub(super) fn eval_inline_query(&self, id: NodeId, expr: &str, cx: &App) -> (Rc<[NodeId]>, bool) {
        let view = self.eval_inline_query_page(id, expr, cx);
        let has_more = view.all.len() > INLINE_QUERY_LIMIT;
        let shown: Rc<[NodeId]> = Rc::from(&view.all[view.start..view.end]);
        (shown, has_more)
    }

    pub fn eval_inline_query_page(&self, id: NodeId, expr: &str, cx: &App) -> InlineQueryPageView {
        let all = self.eval_inline_query_all(id, expr, cx);
        let total = all.len();
        let page_count = total.div_ceil(INLINE_QUERY_LIMIT).max(1);
        let page = self.inline_query_pages.get(&id).copied().unwrap_or(0).min(page_count - 1);
        let start = page * INLINE_QUERY_LIMIT;
        let end = (start + INLINE_QUERY_LIMIT).min(total);
        InlineQueryPageView { all, page, page_count, start, end }
    }

    pub fn set_inline_query_page(&mut self, id: NodeId, page: usize, cx: &mut Context<Self>) {
        if page == 0 {
            self.inline_query_pages.remove(&id);
        } else {
            self.inline_query_pages.insert(id, page);
        }
        let src = self.session.read(cx).ws.tree.source(id);
        self.heights.invalidate_row(src);
        self.heights.invalidate_row(id);
        cx.notify();
    }

    pub(super) fn inline_query_metrics(&self, id: NodeId, cx: &App) -> Option<InlineQueryMetrics> {
        // Editing displays the literal query, not the ellipsized chip.
        // Returning None also keeps its height key distinct from a folded hit.
        if self.edit_target() == Some(Target::Text(id)) {
            return None;
        }
        let tree = &self.session.read(cx).ws.tree;
        let node = tree.get(id)?;
        let src = tree.content(id);
        if src.kind == BlockKind::Code {
            return None;
        }
        let expr = markup::parse_inline_query(&src.text)?;
        if self.link_fold_override().unwrap_or(node.collapsed) || expr.is_empty() {
            return Some(InlineQueryMetrics { expanded: false, result_count: 0, has_more: false });
        }
        let view = self.eval_inline_query_page(id, expr, cx);
        let shown_count = view.end - view.start;
        let has_footer = view.all.len() > INLINE_QUERY_LIMIT;
        Some(InlineQueryMetrics { expanded: true, result_count: shown_count, has_more: has_footer })
    }

    pub(super) fn inline_query_extra_height(m: InlineQueryMetrics, note_line_h: f32) -> f32 {
        if !m.expanded {
            return 0.0;
        }
        QueryResults::height(m.result_count, m.has_more, note_line_h)
    }

    pub(super) fn locate_query_match(&mut self, hit_id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let (exists, has_kids, parent) = {
            let s = self.session.read(cx);
            let src = s.ws.tree.source(hit_id);
            (s.ws.tree.contains(hit_id), s.ws.tree.has_children(src), s.ws.tree.parent(hit_id))
        };
        if !exists {
            return;
        }
        if has_kids || parent == ROOT {
            self.zoom_to(hit_id, window, cx);
        } else {
            cx.emit(PageEvent::FocusRestoreAndOpen { parent, focus_node: hit_id });
        }
    }

    /// Called only for mounted mirrors, never while estimating thousands of
    /// offscreen rows. The row already shows its own text: end the margin
    /// at its parent and include the target itself in the full hover path.
    pub(super) fn mirror_source_path(&self, source: NodeId, cx: &App) -> String {
        let s = self.session.read(cx);
        let parents = s.ws.tree.ancestors(source);
        if parents.is_empty() {
            return self.root_title.as_deref().map(str::to_owned).unwrap_or_else(|| s.crumb_label(ROOT));
        }
        parents.into_iter().map(|id| s.crumb_label(id)).collect::<Vec<_>>().join(" › ")
    }

    pub(super) fn render_mirror_source(&self, id: NodeId, source: NodeId, layout: MarkLayout, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let s = self.session.read(cx);
        let tree = &s.ws.tree;
        let workspace = tree.instance_id();
        let path = self.mirror_source_path(source, cx);
        let full = format!("{} › {}", path, s.crumb_label(source));
        let tips = QueryTipScope::new(tree, self.heights.viewport_epoch(), 0, layout.source, layout.line, theme.ui_scale);
        flowie_ui::components::outline::rows::outline_mirror_source(
            &theme,
            ("mirror-source", tips.owner(id, source, 0, false)).into(),
            path.into(),
            full.into(),
            layout,
            cx.listener(move |this, _, window, cx| {
                // Sync, retargeting or workspace replacement can invalidate a painted path.
                if !this.is_composing()
                    && this.session.read(cx).ws.tree.instance_id() == workspace
                    && this.mirror_source(id, cx) == Some(source)
                {
                    this.locate_node(source, window, cx);
                }
            }),
        )
    }

    fn render_inline_query_chip(
        &self,
        id: NodeId,
        expr: &str,
        raw_len: usize,
        line_h: f32,
        count_label: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let note_h = self.config.read(cx).config().line_spacing.scale_line_h(theme.content.note.line_height);
        outline_query_chip(
            &theme,
            ("inline-query-chip", id.as_usize()).into(),
            expr,
            t!("outline.query_empty"),
            query_chip_height(line_h, note_h),
            note_h,
            count_label,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if ev.modifiers.shift {
                    this.shift_click(id, cx);
                    return;
                }
                this.begin_edit(Target::Text(id), raw_len, false, cx);
                window.focus(&this.focus, cx);
            }),
        )
        .into_any_element()
    }

    pub(super) fn live_row_source(&self, id: NodeId, tree: &flowie_core::Tree) -> Option<NodeId> {
        if !tree.contains(id) {
            return None;
        }
        if id.is_virtual() && id != self.model.zoom {
            // Virtual IDs stay resolvable after their mirror disappears. Also
            // check the projected path if the page has not refreshed yet.
            let ix = self.model.row_index(id)?;
            let mut depth = self.model.rows[ix].depth;
            let mut rows = self.model.rows[..ix].iter().rev();
            let mut child = id;
            while child.is_virtual() && child != self.model.zoom {
                let parent = if depth == 0 {
                    self.model.zoom
                } else {
                    depth -= 1;
                    rows.find(|r| r.depth == depth)?.id
                };
                if !tree.contains(parent) || tree.parent(child) != tree.source(parent) {
                    return None;
                }
                child = parent;
            }
        }
        Some(tree.source(id))
    }

    fn toggle_painted_checkbox(&mut self, hit: PaintedRow, cx: &mut Context<Self>) {
        // A sync or workspace switch can land before the painted row is refreshed.
        let tree = &self.session.read(cx).ws.tree;
        if tree.instance_id() == hit.tree_id
            && self.live_row_source(hit.row, tree) == Some(hit.source)
            && tree.get(hit.source).is_some_and(|src| src.kind == BlockKind::Todo && src.completed == hit.completed)
        {
            self.toggle_checkbox(hit.row, cx);
        }
    }

    fn render_inline_query_results(
        &self,
        id: NodeId,
        expr: String,
        view: &InlineQueryPageView,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let line_h = self.config.read(cx).config().line_spacing.scale_line_h(theme.content.note.line_height);
        let session = self.session.read(cx);
        let tree = &session.ws.tree;
        let page = view.page;
        let tips = QueryTipScope::new(tree, self.heights.viewport_epoch(), page, width, line_h, theme.ui_scale);
        // Cache one parent label for this paint, never a whole hit list. Renames
        // and the first source on the next page need a fresh label.
        let mut previous = None;
        let hits = view.all[view.start..view.end].iter().copied().enumerate().map(|(slot, hit_id)| {
            let src = tree.content(hit_id);
            let parent = tree.parent(hit_id);
            let (label, continued) = query_source(&mut previous, parent, |id| session.crumb_label(id));
            QueryHit {
                target: PaintedRow { tree_id: tree.instance_id(), row: hit_id, source: src.id, completed: src.completed },
                id_salt: hit_id.as_usize(),
                todo: src.kind == BlockKind::Todo,
                completed: src.completed,
                snippet: query_hit_label(&src.text, &src.note),
                source: QuerySourceProps { owner_id: tips.owner(hit_id, parent, slot, continued), label, continued, line_h },
            }
        });
        let total = view.all.len();
        let pagination = (total > INLINE_QUERY_LIMIT).then(|| QueryPaginationProps {
            id_salt: id.as_usize(),
            page,
            page_count: view.page_count,
            range_label: t!("outline.query_page_range", start = view.start + 1, end = view.end, total = total).into(),
            prev_label: t!("outline.query_prev"),
            next_label: t!("outline.query_next"),
            show_all_label: t!("outline.query_show_all"),
            width,
            line_h,
            row_pad: QueryResults::ROW_PAD,
        });
        let show_all = pagination.is_some().then_some(expr);
        let results = QueryResults { id_salt: id.as_usize(), line_h, empty_label: t!("outline.query_no_matches"), pagination };
        results.paint(
            &theme,
            hits,
            cx.listener(move |this, intent: &QueryResultIntent<PaintedRow>, window, cx| match *intent {
                QueryResultIntent::Locate(hit) => this.locate_query_match(hit.row, window, cx),
                QueryResultIntent::Toggle(hit) => this.toggle_painted_checkbox(hit, cx),
                QueryResultIntent::Page(QueryPaginationIntent::Prev) => this.set_inline_query_page(id, page.saturating_sub(1), cx),
                QueryResultIntent::Page(QueryPaginationIntent::Next) => this.set_inline_query_page(id, page + 1, cx),
                QueryResultIntent::Page(QueryPaginationIntent::ShowAll) => {
                    if let Some(expr) = &show_all {
                        this.search_for(expr, window, cx);
                    }
                }
            }),
        )
    }

    fn render_marker(
        &mut self,
        id: NodeId,
        role: SearchRole,
        leaving: bool,
        selected: bool,
        active: bool,
        line_h: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let searching = !self.model.query.is_empty();
        let can_drag = !self.reading_mode && self.model.query.is_empty() && self.search_task.is_none() && !leaving;
        let ancestor = role == SearchRole::Ancestor;
        let (kind, is_mirror, hit, has_kids, collapsed, number, unread) = {
            let s = self.session.read(cx);
            let node = s.ws.tree.node(id);
            let src_id = s.ws.tree.source(id);
            let src = s.ws.tree.node(src_id);
            let kind = src.kind;
            let number =
                if kind == BlockKind::Numbered { Some(self.numbering.number(&s.ws.tree, id, s.hide_completed) as usize) } else { None };
            let hit = PaintedRow { tree_id: s.ws.tree.instance_id(), row: id, source: src_id, completed: src.completed };
            (kind, node.mirror != ROOT, hit, s.ws.tree.has_children(src_id), node.collapsed, number, s.unread(id).is_some())
        };
        let completed = hit.completed;
        let folded_dot = !searching && self.link_fold_override().unwrap_or(collapsed) && has_kids;
        let dot_completed = completed || ancestor;
        let side_mirror_color =
            shows_side_mirror(kind, is_mirror).then_some(if dot_completed { theme.colors.muted } else { theme.colors.accent });
        let glyph = if kind == BlockKind::Todo {
            let complete_p = self.anims.t(id, Channel::Complete).map(|t| PRESET.curve.sample(t));
            outline_checkbox_glyph_with_progress(&theme, completed, complete_p)
        } else if let Some(n) = number {
            outline_number_glyph(&theme, n)
        } else if kind == BlockKind::Paragraph {
            outline_hover_dot_glyph(&theme)
        } else {
            outline_dot(theme, &theme.content, dot_style_for_kind(kind, folded_dot, is_mirror, dot_completed, active)).into_any_element()
        };
        let marker = outline_marker(
            &theme,
            OutlineMarkerProps {
                id: ("bullet", id.as_usize()).into(),
                line_h,
                top_offset: if kind == BlockKind::Code { 4. } else { 0. },
                align_end: number.is_some(),
                side_mirror_color,
                unread,
                checkbox_label: (kind == BlockKind::Todo).then(|| t!("menu.format.todo")),
                checkbox_checked: completed,
                glyph,
            },
        );
        if kind == BlockKind::Todo {
            let marker = marker.debug_selector(move || format!("outline-box-{}", id.as_usize()));
            let todo = marker.on_click(cx.listener(move |this, _, _, cx| this.toggle_painted_checkbox(hit, cx))).on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if !this.compact_capture {
                        this.open_bullet_menu(id, ev.position, cx);
                    }
                }),
            );
            return if !can_drag {
                todo.into_any_element()
            } else {
                let page = cx.weak_entity();
                todo.on_drag(self.make_lazy_drag_node(id, selected), move |drag, _, _, cx| {
                    let (label, count) = page
                        .read_with(cx, |p, cx| {
                            let ids = drag.resolve_ids_in(p, cx);
                            let label = drag.resolve_label_in(p, cx);
                            (label, ids.len())
                        })
                        .unwrap_or_else(|_| (SharedString::default(), 1));
                    cx.new(|_| DragPreview { label, count, theme })
                })
                .into_any_element()
            };
        }
        let base = if unread { self.popover_anchor(marker, PopoverKind::Import(id), false, cx) } else { marker };
        let dot = base
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.compact_capture {
                    if !this.reading_mode {
                        let len = {
                            let s = this.session.read(cx);
                            if !s.ws.tree.contains(id) {
                                return;
                            }
                            s.ws.tree.content(id).text.len()
                        };
                        this.start_edit(Target::Text(id), len, window, cx);
                    }
                } else {
                    this.zoom_to(id, window, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if !this.compact_capture {
                        this.open_bullet_menu(id, ev.position, cx);
                    }
                }),
            );
        if !can_drag {
            dot.into_any_element()
        } else {
            let page = cx.weak_entity();
            dot.on_drag(self.make_lazy_drag_node(id, selected), move |drag, _, _, cx| {
                let (label, count) = page
                    .read_with(cx, |p, cx| {
                        let ids = drag.resolve_ids_in(p, cx);
                        let label = drag.resolve_label_in(p, cx);
                        (label, ids.len())
                    })
                    .unwrap_or_else(|_| (SharedString::default(), 1));
                cx.new(|_| DragPreview { label, count, theme })
            })
            .into_any_element()
        }
    }

    fn render_ghost(&self, ix: usize, left: f32, cx: &App) -> AnyElement {
        let d = self.model.display[ix];
        let real = self.session.read(cx).ws.tree.resolve(d.row.id);
        let Some(node) = self.model.ghosts.get(&real) else { return div().into_any_element() };
        let theme = cx.theme();
        let spacing = self.config.read(cx).config().line_spacing;
        let p = 1.0 - PRESET.curve.sample(self.anims.t(d.row.id, Channel::Leave).unwrap_or(1.0));
        let line_h = spacing.line_h();
        let pad_v = 3.0 + spacing.extra_row_pad();
        let est_h = line_h * (1.0 + (node.text.len() as f32 / 90.0).floor()) + 2.0 * pad_v;
        outline_ghost_row(&theme, left, line_h, pad_v, est_h, p, markup::plain_text(&node.text))
    }

    pub(super) fn reading_thread(&self, window: &Window) -> Option<ReadingThread> {
        if self.reading_mode || !self.focus.is_focused(window) {
            return None;
        }
        let id = self.edit_target().map(|target| target.node()).or_else(|| self.model.block.map(|b| b.head))?;
        let rows = &self.model.display;
        let index = self.model.display_pos.fast_window_lookup(rows, id)?;
        ReadingThread::at(rows, index)
    }

    // Offscreen height prediction needs no active path.
    pub(super) fn render_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.render_ink_row(ix, None, window, cx)
    }

    pub(super) fn render_ink_row(
        &mut self,
        ix: usize,
        thread: Option<ReadingThread>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ix) = ix.checked_sub(HEAD) else { return self.render_page_header(window, cx) };
        if ix >= self.model.display.len() {
            return self.render_footer(window, cx);
        }
        let d = self.model.display[ix];
        let id = d.row.id;
        let theme = cx.theme();
        // A resize must reflow before the first click; the height cache still
        // describes the previous paint at the start of this frame.
        let column = self.content_width(window, cx);
        let grid = OutlineGrid::new(column, &theme.content);
        let left = grid.row_left(d.row.depth);
        let Some((src_id, kind, collapsed, has_kids, has_note, text_len, inline_query)) = ({
            let s = self.session.read(cx);
            s.ws.tree.get(id).map(|node| {
                let src_id = s.ws.tree.source(id);
                let has_kids = s.ws.tree.has_children(src_id);
                let src = s.ws.tree.node(src_id);
                let kind = src.kind;
                let inline_query = (kind != BlockKind::Code).then(|| markup::parse_inline_query(&src.text).map(str::to_string)).flatten();
                (src_id, kind, node.collapsed, has_kids, !src.note.is_empty(), src.text.len(), inline_query)
            })
        }) else {
            return self.render_ghost(ix, left, cx);
        };

        let editing_text = self.edit.as_ref().is_some_and(|e| e.target == Target::Text(id));
        let editing_note = self.edit.as_ref().is_some_and(|e| e.target == Target::Note(id));
        let menu_target = !d.leaving && self.menu_target == Some(id);
        let selected = !d.leaving && self.menu_target.is_none() && self.is_display_row_block_selected(ix, cx);
        let editing_row = (editing_text || editing_note) && self.menu_target.is_none_or(|t| t == id);
        // Borrow only the frameless underlay. Never select a block or create an editor.
        let reading_hit = self.reading_mode
            && self.reading_match == Some(id)
            && d.row.role == SearchRole::Match
            && !d.leaving
            && self.menu_target.is_none();
        let row_wash = selected || menu_target;
        let spacing = self.config.read(cx).config().line_spacing;
        let (font_size, line_h, top_pad) = row_metrics_with(kind, spacing, &theme.content);
        let bottom_pad = 3.0 + spacing.extra_row_pad();
        let note_line_h = spacing.scale_line_h(theme.content.note.line_height);

        let reduced = prefers_reduced_motion(cx);
        let mut p = 1.0;
        let mut row_motion: Option<MotionFrame> = None;
        if d.leaving {
            let frame = PRESET.exit_frame(self.anims.t(id, Channel::Leave).unwrap_or(1.0), reduced);
            p = 1.0 - frame.progress;
            row_motion = Some(frame);
        } else if let Some(t) = self.anims.t(id, Channel::Enter) {
            let frame = PRESET.enter_frame(t, reduced);
            p = frame.progress;
            row_motion = Some(frame);
        }
        let est_lines = 1.0 + (text_len as f32 / 90.0).floor();
        let image_h = self
            .row_image(id, cx)
            .map_or(0., |(_, info)| Self::scaled_image_frame(info, self.heights.column, d.row.depth, &theme.content).1 + 6.);
        let est_h = line_h * est_lines + top_pad + bottom_pad + if has_note { note_line_h + 2.0 } else { 0.0 } + image_h;

        let fold_p = self.anims.t(id, Channel::Fold).map(|t| PRESET.curve.sample(t)).unwrap_or(1.0);
        let collapsed = self.link_fold_override().unwrap_or(collapsed);
        let angle = if collapsed { 90.0 * (1.0 - fold_p) } else { 90.0 * fold_p };

        let searching = !self.model.query.is_empty();
        let is_expanded_in_search = searching && (self.model.search_expanded.contains(&id) || self.model.search_expanded.contains(&src_id));
        let foldable = has_kids || inline_query.is_some();
        let picture = self.render_row_image(id, d.row.depth, window, cx);
        let has_picture = picture.is_some();
        let is_query = inline_query.is_some();
        let hide_empty_caption = has_picture && !is_query && text_len == 0 && !editing_text;
        let (text_el, query_results_el) = if let (Some(expr), false) = (inline_query, editing_text) {
            if !collapsed && !expr.is_empty() {
                let view = self.eval_inline_query_page(id, &expr, cx);
                let count = view.all.len().to_string();
                let chip = self.render_inline_query_chip(id, &expr, text_len, line_h, Some(count), cx);
                let width = super::heights::row_text_width(column, d.row.depth, kind, &theme.content);
                let results = self.render_inline_query_results(id, expr, &view, width, cx);
                (Some(chip), Some(results))
            } else {
                let chip = self.render_inline_query_chip(id, &expr, text_len, line_h, None, cx);
                (Some(chip), None)
            }
        } else if hide_empty_caption {
            (None, None)
        } else {
            (Some(self.render_node_text_with_role(id, Target::Text(id), d.row.role, row_wash, window, cx)), None)
        };
        let note_el = (has_note || editing_note)
            .then(|| self.render_node_text_with_role(id, Target::Note(id), SearchRole::None, row_wash, window, cx));
        let track = thread.filter(|t| !d.leaving && (t.start..=t.end).contains(&ix)).map(|t| t.level);
        let active = !self.reading_mode
            && !d.leaving
            && self.focus.is_focused(window)
            && (editing_row || self.model.block.is_some_and(|b| b.head == id) || track == Some(d.row.depth));
        let marker = self.render_marker(id, d.row.role, d.leaving, selected, active, line_h, cx);
        let width = super::heights::row_text_width(column, d.row.depth, kind, &theme.content);
        let caption = has_picture || (is_query && !editing_text);
        let (marks, summary, layout) = self.row_layout(id, d.row.depth, width, &theme, line_h, caption, cx);
        let mut rail = self.render_row_marks(id, marks, layout, cx);
        let summary = summary.map(|count| self.render_row_summary(id, count, layout, line_h, cx));

        let drop_indicator = (!d.leaving).then(|| self.drop.filter(|t| t.node == id)).flatten().map(|t| {
            // The upper half of this row and lower half of the preceding
            // live row must paint exactly the same gap, even during a fold.
            let above = if t.below {
                d.row.depth
            } else {
                let live = ix - self.model.leaving_indices.partition_point(|&leaving| leaving < ix);
                live.checked_sub(1).and_then(|i| self.model.rows.get(i)).map_or(0, |row| row.depth)
            };
            (grid.drop_left_after(above, t.depth), t.below)
        });

        let gutter_offset = if kind == BlockKind::Code { 4. } else { 0. };
        let (chevron_left, hit_width, glyph_size) = fold_chevron_geometry(left, &theme.content);
        // Use the visible projection, not the document: a folded or filtered
        // branch must not leave a dangling line beside its note.
        let branch_start = (!d.leaving
            && !matches!(kind, BlockKind::Paragraph | BlockKind::Quote)
            && self.model.display.get(ix + 1).is_some_and(|next| !next.leaving && next.row.depth > d.row.depth))
        .then(|| top_pad + gutter_offset + line_h * 0.5 + theme.content.len(10.));
        let can_fold = if searching { has_kids } else { foldable };
        let expanded = if searching { is_expanded_in_search } else { !collapsed };
        let gap = can_fold.then(|| disclosure_gap(top_pad + gutter_offset, line_h, hit_width));
        // Only branches reserve a hover target. Leaves pass clicks through to the guide.
        let chevron = can_fold.then(|| {
            let angle = match (searching, expanded) {
                (true, true) => 90.,
                (true, false) => 0.,
                _ => angle,
            };
            outline_disclosure(
                &theme,
                OutlineDisclosureProps {
                    id: ("chevron", id.as_usize()).into(),
                    left: chevron_left,
                    top: top_pad + gutter_offset,
                    width: hit_width,
                    height: line_h,
                    glyph_size,
                    expanded,
                    angle_deg: angle,
                    label: if expanded { t!("menu.outline.collapse") } else { t!("menu.outline.expand") },
                },
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.click_fold_arrow(id, window, cx);
                }),
            )
            .into_any_element()
        });

        let is_caption_style = has_picture && !is_query;
        let text_row = text_el.map(|text_el| {
            // A heading's line is taller than its marks: centre them on it, like the summary.
            let inline_rail = (!layout.below)
                .then(|| rail.take())
                .flatten()
                .map(|marks| div().flex_none().h(px(line_h)).flex().items_center().child(marks).into_any_element());
            outline_text_row(&theme, is_caption_style, note_line_h, text_el, inline_rail.into_iter().chain(summary))
        });

        let content = outline_row_content(&theme, row_content_style(kind, font_size, line_h))
            .children(picture)
            .children(text_row)
            .children(rail)
            .children(note_el.map(|n| outline_note_slot(&theme, note_line_h, n)))
            .children(query_results_el)
            .into_any_element();

        let flash_k = self.anims.t(id, Channel::Flash).map(|t| (1.0 - ease_in_out(t)).clamp(0.0, 1.0));
        let continuing_prev = selected && ix > 0 && !self.model.display[ix - 1].leaving && self.is_display_row_block_selected(ix - 1, cx);
        let continuing_next = selected
            && ix + 1 < self.model.display.len()
            && !self.model.display[ix + 1].leaving
            && self.is_display_row_block_selected(ix + 1, cx);

        outline_row_with_motion(
            OutlineRowProps {
                id: ("row", id.as_usize()).into(),
                depth: d.row.depth,
                top_pad,
                bottom_pad,
                section_gap: section_gap(kind, &theme.content),
                grid,
                selected,
                menu_target,
                continuing_prev,
                continuing_next,
                editing: editing_row || reading_hit,
                interactive: !self.reading_mode && !d.leaving,
                flash_k,
                clip_progress: p,
                est_height: est_h + layout.spare,
                disclosure_gap: gap,
                branch_start,
                active_thread_level: track,
                drop_indicator,
                chevron,
                marker,
                content,
                theme: &theme,
            },
            row_motion,
        )
        .when(!d.leaving && !self.compact_capture, |el| {
            el.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_bullet_menu(id, ev.position, cx);
                }),
            )
        })
        .when(!d.leaving, |el| {
            el.on_drop(cx.listener(move |this, paths: &gpui::ExternalPaths, _, cx| {
                if this.reading_mode {
                    return;
                }
                let images: Vec<std::path::PathBuf> =
                    paths.paths().iter().filter(|p| flowie_ui::image::is_image_path(p)).cloned().collect();
                let (parent, index) = {
                    let s = this.session.read(cx);
                    (s.ws.tree.parent(id), s.ws.tree.index_in_parent(id) + 1)
                };
                this.insert_image_files(&images, Some((parent, index)), cx);
            }))
        })
        .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
            if this.reading_mode || ev.pressed_button != Some(MouseButton::Left) {
                return;
            }
            if let Some(e) = this.edit.as_ref() {
                if e.selecting_with_mouse {
                    if let Target::Text(from) = e.target {
                        if from != id && from != this.model.zoom && this.model.row_index(from).is_some() {
                            this.set_block_only(Some(BlockSel { anchor: from, head: id }), cx);
                            this.mouse_block = true;
                            cx.notify();
                        }
                    }
                }
            } else if this.mouse_block {
                if let Some(b) = this.model.block.as_mut() {
                    if b.head != id {
                        b.head = id;
                        cx.notify();
                    }
                }
            }
        }))
        .into_any_element()
    }
}

#[cfg(all(test, debug_assertions))]
mod query_card_tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use crate::services::session::DocumentSession;
    use flowie_core::{Node, Tree};
    use flowie_doc::Workspace;
    use gpui::{point, px, size, Entity, Modifiers, TestAppContext};
    use std::cell::RefCell;

    struct Board {
        session: Entity<DocumentSession>,
        page_id: NodeId,
        cards: [NodeId; 2],
        folder: NodeId,
        tasks: Vec<NodeId>,
    }

    fn board(cx: &mut TestAppContext, count: usize) -> Board {
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let (page_id, cards, folder, tasks) = session.update(cx, |s, cx| {
            let tree = &mut s.ws.tree;
            // Stable IDs let the GPUI probe use literal debug selectors.
            let mut add = |id: usize, parent, index, text: &str, kind| {
                let id = NodeId(id as u128);
                let mut node = Node::new(id, parent, tree.rank_at(parent, index));
                node.text = text.into();
                node.kind = kind;
                tree.put(node);
                id
            };
            let page_id = add(3, ROOT, 0, "Queries", BlockKind::Bullet);
            let cards = [0, 1].map(|i| add(i + 1, page_id, i, "{{query is:todo}}", BlockKind::Bullet));
            let folder = add(4, ROOT, 1, "Shared list", BlockKind::Bullet);
            let tasks = (0..count).map(|i| add(i + 101, folder, i, "同名任务", BlockKind::Todo)).collect();
            s.commit_structure(None, None, None, false, false, cx);
            (page_id, cards, folder, tasks)
        });
        Board { session, page_id, cards, folder, tasks }
    }

    #[gpui::test]
    fn inline_query_card_clicks_follow_the_second_page_not_the_first_card(cx: &mut TestAppContext) {
        let Board { session, page_id, cards, folder, tasks } = board(cx, 22);
        let [first, second] = cards;
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, page_id, Default::default(), cx));
        cx.simulate_resize(size(px(1000.), px(820.)));
        cx.run_until_parked();
        let visits = Rc::new(RefCell::new(Vec::new()));
        let seen = visits.clone();
        let _sub = cx.update(|_, cx| {
            cx.subscribe(&page, move |_, ev: &PageEvent, _| {
                if matches!(ev, PageEvent::FocusRestoreAndOpen { .. } | PageEvent::Navigate(_)) {
                    seen.borrow_mut().push(ev.clone());
                }
            })
        });
        page.update(cx, |p, cx| {
            p.set_reading_mode(true, cx);
            p.scroll_to_ratio(1., None, cx);
        });
        cx.run_until_parked();
        assert!(page.read_with(cx, |p, cx| p.scroll_px(cx) > 0.));
        let next = cx.debug_bounds("query-next-2").expect("second card footer");
        cx.simulate_click(next.center(), Modifiers::none());
        cx.run_until_parked();
        page.read_with(cx, |p, cx| {
            assert_eq!(p.eval_inline_query_page(first, "is:todo", cx).page, 0);
            assert_eq!(p.eval_inline_query_page(second, "is:todo", cx).page, 1);
        });

        let checkbox = cx.debug_bounds("query-box-2-0").expect("task 21");
        cx.simulate_click(checkbox.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(visits.borrow().is_empty(), "checking a result must not open it");
        assert!(page.read_with(cx, |p, _| p.reading_mode && p.edit.is_none() && p.model.zoom == page_id));
        session.read_with(cx, |s, _| {
            for (i, &id) in tasks.iter().enumerate() {
                assert_eq!(s.ws.tree.node(id).completed, i == 20, "task {i}");
            }
        });
        page.update(cx, |p, cx| p.set_reading_mode(false, cx));
        session.update(cx, |s, cx| assert!(s.undo(cx).is_some()));
        cx.run_until_parked();
        assert!(session.read_with(cx, |s, _| tasks.iter().all(|&id| !s.ws.tree.node(id).completed)));

        // One-pixel continuation stroke, inset by 3px plus 4px row padding.
        let row = cx.debug_bounds("query-row-2-1").expect("task 22");
        cx.simulate_click(point(row.right() - px(7.5), row.center().y), Modifiers::none());
        cx.run_until_parked();
        assert!(matches!(
            visits.borrow().as_slice(),
            [PageEvent::FocusRestoreAndOpen { parent, focus_node }] if *parent == folder && *focus_node == tasks[21]
        ));
        assert!(session.read_with(cx, |s, _| tasks.iter().all(|&id| !s.ws.tree.node(id).completed)));
    }

    // Deliver a document change after the press, before the page receives its refresh event.
    fn click_across_change(cx: &mut TestAppContext, change: &str, query: bool) -> (Option<bool>, bool) {
        let Board { session, page_id, folder, tasks, .. } = board(cx, 2);
        let (hit, other) = (tasks[0], tasks[1]);
        let (root, selector) = if query { (page_id, "query-box-1-0") } else { (folder, "outline-box-101") };
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, root, Default::default(), cx));
        cx.simulate_resize(size(px(960.), px(600.)));
        cx.run_until_parked();
        let at = cx.debug_bounds(selector).expect("first task").center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        session.update(cx, |s, _| {
            let tree = &mut s.ws.tree;
            match change {
                "delete" => tree.delete(hit),
                "mirror" => {
                    let mut row = tree.node(hit).clone();
                    row.mirror = other;
                    tree.put(row);
                }
                "workspace" => {
                    let next = Tree::from_nodes(tree.nodes().cloned());
                    s.ws = Workspace::new(next);
                }
                "kind" => tree.set_kind(hit, BlockKind::Bullet),
                "checked" => tree.set_completed(hit, true),
                "unrelated" => tree.set_note(other, "new note"),
                _ => unreachable!(),
            }
        });
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        session.read_with(cx, |s, _| (s.ws.tree.get(hit).map(|n| n.completed), s.ws.tree.node(other).completed))
    }

    #[gpui::test]
    fn inline_query_card_drops_a_click_on_a_deleted_task(cx: &mut TestAppContext) {
        assert_eq!(click_across_change(cx, "delete", true), (None, false));
    }

    #[gpui::test]
    fn outline_checkbox_drops_a_click_on_a_deleted_task(cx: &mut TestAppContext) {
        assert_eq!(click_across_change(cx, "delete", false), (None, false));
    }

    fn check_task_changes(cx: &mut TestAppContext, query: bool) {
        let mut unexpected = Vec::new();
        for change in ["mirror", "workspace", "kind", "checked", "unrelated"] {
            let actual = click_across_change(cx, change, query);
            if actual != (Some(matches!(change, "checked" | "unrelated")), false) {
                unexpected.push((change, actual));
            }
        }
        assert!(unexpected.is_empty(), "{unexpected:?}");
    }

    #[gpui::test]
    fn inline_query_card_does_not_redirect_or_reverse_a_stale_check(cx: &mut TestAppContext) {
        check_task_changes(cx, true);
    }

    #[gpui::test]
    fn outline_checkbox_does_not_redirect_or_reverse_a_stale_check(cx: &mut TestAppContext) {
        check_task_changes(cx, false);
    }

    #[gpui::test]
    fn resume_caret_rejects_wrong_page_and_split_utf8(cx: &mut TestAppContext) {
        let Board { session, folder, tasks, .. } = board(cx, 1);
        let id = tasks[0];
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let page = cx.new(|cx| NodePage::new(session, config, folder, Default::default(), cx));
        page.update(cx, |p, cx| {
            let before = p.caret();
            for saved in [format!("{ROOT}:{id}:3:false"), format!("{folder}:{id}:1:false"), String::new()] {
                p.resume_caret(&saved, cx);
                assert_eq!(p.caret(), before);
            }
            p.resume_caret(&format!("{folder}:{id}:3:false"), cx);
            assert_eq!(p.caret(), Some(flowie_core::Caret::text(id, 3)));
        });
    }

    #[gpui::test]
    fn outline_checkbox_accepts_a_click_ten_pixels_right_of_the_glyph(cx: &mut TestAppContext) {
        let Board { session, folder, tasks, .. } = board(cx, 1);
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, folder, Default::default(), cx));
        cx.simulate_resize(size(px(960.), px(600.)));
        cx.run_until_parked();
        let marker = cx.debug_bounds("outline-box-101").unwrap();
        cx.simulate_click(point(marker.left() + px(19.), marker.center().y), Modifiers::none());
        cx.run_until_parked();
        session.read_with(cx, |s, _| assert!(s.ws.tree.node(tasks[0]).completed));
    }

    #[gpui::test]
    fn outline_checkbox_toggles_the_same_mirror_again_after_repaint(cx: &mut TestAppContext) {
        let Board { session, folder, tasks, .. } = board(cx, 2);
        let (mirror, source) = (tasks[0], tasks[1]);
        session.update(cx, |s, cx| {
            assert!(s.ws.tree.set_mirror(mirror, source));
            s.commit_structure(None, None, None, false, false, cx);
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, folder, Default::default(), cx));
        cx.simulate_resize(size(px(960.), px(600.)));
        cx.run_until_parked();
        for checked in [true, false] {
            let marker = cx.debug_bounds("outline-box-101").expect("mirror checkbox");
            cx.simulate_click(marker.center(), Modifiers::none());
            cx.run_until_parked();
            session.read_with(cx, |s, _| {
                assert_eq!(s.ws.tree.node(source).completed, checked);
                assert!(!s.ws.tree.node(mirror).completed);
            });
        }
        session.update(cx, |s, cx| assert!(s.undo(cx).is_some()));
        cx.run_until_parked();
        assert!(session.read_with(cx, |s, _| s.ws.tree.node(source).completed));
    }

    #[gpui::test]
    fn outline_checkbox_requires_the_clicked_projection_before_refresh(cx: &mut TestAppContext) {
        for keep in [true, false] {
            let Board { session, folder, tasks, .. } = board(cx, 1);
            let source = tasks[0];
            let (first, second) = session.update(cx, |s, cx| {
                let first = s.ws.tree.create_mirror(folder, ROOT, 2).unwrap();
                let second = s.ws.tree.create_mirror(folder, ROOT, 3).unwrap();
                s.commit_structure(None, None, None, false, false, cx);
                (first, second)
            });
            let row = flowie_core::tree::virtual_id(first, source);
            let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
            let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
            cx.simulate_resize(size(px(960.), px(960.)));
            cx.run_until_parked();
            // The source and both projected tasks share the same indentation.
            let x = cx.debug_bounds("outline-box-101").expect("source checkbox").center().x;
            let bounds = page.read_with(cx, |p, _| p.list.bounds_for_item(p.list_item(row).unwrap()).unwrap());
            let at = point(x, bounds.center().y);
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
            session.update(cx, |s, _| {
                s.ws.tree.trash(if keep { second } else { first });
                assert!(s.ws.tree.contains(row));
            });
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
            assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(source).completed), keep);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{indent_guides, outline_marker_width, OUTLINE_MARKER_GAP, PAD_X};
    use flowie_ui::components::outline::mirror_annotation_geometry;
    use flowie_ui::ui::theme::{ContentMetrics, CONTENT_SIZES};

    #[test]
    fn margin_rail_keeps_the_text_column_and_unbroken_two_digit_counts() {
        let marks = RowMarks { template: Some(0), references: 12, mirror_source: None };
        for (column, depth) in [(320., 6), (390., 5), (320., 0), (390., 0)] {
            for size in [15., 24.] {
                let mut theme = Theme::light();
                theme.content = ContentMetrics::from_base(size);
                theme.ui_scale = 18. / 13.;
                let width = super::super::heights::row_text_width(column, depth, BlockKind::Bullet, &theme.content);
                let plan = marks.layout(width, &theme, theme.content.body.line_height, false);
                assert!(plan.below);
                assert_eq!(plan.text_width, width);
                assert!(plan.links >= 44. * theme.ui_scale);
                assert!(plan.template > 0. && plan.template <= width);
                if !plan.split {
                    assert!(plan.template + MarkLayout::GAP + plan.links <= width);
                }
                assert_eq!(plan.spare, (plan.line + MarkLayout::TOP) * if plan.split { 2. } else { 1. });
            }
        }
        let wide = marks.layout(900., &Theme::light(), 24., false);
        assert!(!wide.below);
        assert_eq!(wide.text_width + 2. * MarkLayout::GAP + wide.template + wide.links, 900.);
        assert_eq!(wide.spare, 0.);
    }

    #[test]
    fn margin_rail_is_real_height_even_without_an_image_caption() {
        let theme = Theme::light();
        let image = 140. + 6.;
        let empty = RowMarks::default().layout(900., &theme, 24., true);
        let labels = RowMarks { template: None, references: 12, mirror_source: None }.layout(900., &theme, 24., true);
        assert_eq!(empty.body_height(image, 24.), image);
        assert!(labels.below);
        assert_eq!(labels.body_height(image, 24.), image + MarkLayout::TOP + labels.line);
        assert_eq!(labels.body_height(image + 40., 24.), image + 40. + MarkLayout::TOP + labels.line);
        assert_eq!(labels.text_width, 900.);
    }

    #[test]
    fn inline_query_grid_counts_only_the_gaps_between_visible_rows() {
        let extra = |expanded, result_count, has_more| {
            NodePage::inline_query_extra_height(InlineQueryMetrics { expanded, result_count, has_more }, 20.)
        };
        assert_eq!(extra(false, 0, false), 0.);
        assert_eq!(extra(true, 0, false), 28.); // empty message
        assert_eq!(extra(true, 1, false), 28.);
        assert_eq!(extra(true, 20, false), 522.);
        assert_eq!(extra(true, 20, true), 548.);
        assert_eq!(extra(true, 5, true), 158.);
        assert_eq!(query_chip_height(19., 16.), 24.);
        assert_eq!(query_chip_height(38., 32.), 38.);
    }

    #[test]
    fn query_sources_follow_adjacent_parent_ids_and_restart_each_page() {
        let mut tree = flowie_core::Tree::new();
        let a = tree.create_at(ROOT, 0, "Notes");
        let b = tree.create_at(ROOT, 1, "Notes");
        let mut previous = None;
        let title = |_| "Notes".to_string();
        assert_eq!(query_source(&mut previous, a, title), ("Notes".into(), false));
        assert_eq!(query_source(&mut previous, a, |_| unreachable!()), ("Notes".into(), true));
        assert!(!query_source(&mut previous, b, title).1);
        assert!(!query_source(&mut previous, a, title).1);

        // A page change or repaint starts with a fresh label, even when
        // the parent straddles two pages or was renamed in the meantime.
        previous = None;
        assert_eq!(query_source(&mut previous, a, |_| "便笺".into()), ("便笺".into(), false));
    }

    #[test]
    fn query_tip_owner_survives_paint_not_scroll_reflow_or_rename() {
        let mut tree = flowie_core::Tree::new();
        let parent = tree.create_at(ROOT, 0, "Indigo");
        let next = tree.create_at(ROOT, 1, "Indigo");
        let hit = tree.create_at(parent, 0, "Task");
        let heights = super::super::heights::Heights::default();
        let scope = |tree: &flowie_core::Tree, page, width| QueryTipScope::new(tree, heights.viewport_epoch(), page, width, 20., 1.);
        let owner = |scope: QueryTipScope| scope.owner(hit, parent, 1, true);
        let tips = scope(&tree, 0, 900.);
        let initial = tips.owner(hit, parent, 1, true);
        assert_eq!(initial, owner(scope(&tree, 0, 900.)));
        assert_ne!(initial, tips.owner(hit, next, 1, true));
        assert_ne!(initial, tips.owner(hit, parent, 2, true));
        assert_ne!(initial, tips.owner(hit, parent, 1, false));
        assert_ne!(initial, owner(scope(&tree, 1, 900.)));
        assert_ne!(initial, owner(scope(&tree, 0, 700.)));

        heights.note_scroll();
        let scrolled = owner(scope(&tree, 0, 900.));
        assert_ne!(initial, scrolled);
        assert_eq!(scrolled, owner(scope(&tree, 0, 900.)));
        heights.note_layout_reset();
        let reset = owner(scope(&tree, 0, 900.));
        assert_ne!(scrolled, reset);
        tree.set_text(parent, "Mounts");
        assert_ne!(reset, owner(scope(&tree, 0, 900.)));
    }

    #[test]
    fn inline_query_labels_use_notes_only_when_the_body_is_blank() {
        assert_eq!(&*query_hit_label("**Task**", "Hidden"), "Task");
        assert_eq!(&*query_hit_label("  \n", "\n**备注**\nsecond"), "备注");
        assert!(time_sensitive("date:Tomorrow"));
        assert!(time_sensitive("before:YESTERDAY"));
        assert!(time_sensitive("changed:1d"));
        assert!(!time_sensitive("is:todo is:open"));
    }

    #[gpui::test]
    fn inline_query_folded_chip_and_literal_editor_use_different_height_keys(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use crate::services::config_store::ConfigStore;
        use crate::services::session::DocumentSession;
        use flowie_core::Tree;
        use flowie_doc::Workspace;
        use gpui::AppContext as _;

        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let id = session.update(cx, |s, cx| {
            let id = s.ws.tree.create_at(ROOT, 0, "{{query is:todo is:open #important #project #this-week}}");
            s.commit_structure(None, None, None, false, false, cx);
            id
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session, config, ROOT, Default::default(), cx));
        cx.simulate_resize(gpui::size(gpui::px(320.), gpui::px(600.)));
        cx.run_until_parked();
        page.update(cx, |p, cx| p.toggle_fold(id, cx));
        cx.run_until_parked();
        let chip = page.read_with(cx, |p, cx| {
            assert!(!p.inline_query_metrics(id, cx).unwrap().expanded);
            p.row_key(id, 0, cx).unwrap().0
        });
        page.update_in(cx, |p, window, cx| p.start_edit(Target::Text(id), 0, window, cx));
        page.read_with(cx, |p, cx| {
            assert!(p.inline_query_metrics(id, cx).is_none());
            assert_ne!(p.row_key(id, 0, cx).unwrap().0, chip);
        });
    }

    #[test]
    fn thread_uses_the_visible_parent_and_stops_at_the_focused_occurrence() {
        use flowie_core::{DisplayRow, Row};
        let row = |depth| DisplayRow { row: Row { id: ROOT, depth, role: SearchRole::None }, leaving: false };
        let mut rows = [0, 1, 2, 3, 1, 2, 1, 0].map(row);
        assert_eq!(ReadingThread::at(&rows, 0), None);
        assert_eq!(ReadingThread::at(&rows, 5), Some(ReadingThread { start: 4, end: 5, level: 1 }));
        assert_eq!(ReadingThread::at(&rows, 6), Some(ReadingThread { start: 0, end: 6, level: 0 }));
        rows[4].leaving = true;
        assert_eq!(ReadingThread::at(&rows, 5), Some(ReadingThread { start: 1, end: 5, level: 1 }));
        assert_eq!(ReadingThread::at(&rows, 4), None);
        assert_eq!(ReadingThread::at(&rows, rows.len()), None);
    }

    #[test]
    fn title_and_first_row_share_a_text_edge_without_starving_a_split_pane() {
        use crate::page::title_inset;
        for size in CONTENT_SIZES {
            let c = ContentMetrics::from_base(f32::from(size));
            for column in [320., 390., 960.] {
                assert_eq!(title_inset(column, &c), OutlineGrid::new(column, &c).left(0) + outline_marker_width(&c) + OUTLINE_MARKER_GAP);
            }
        }
        assert_eq!(title_inset(160., &ContentMetrics::from_base(24.)), PAD_X);
    }

    #[test]
    fn section_breaks_keep_the_original_heading_highlight_and_body_rhythm() {
        use flowie_ui::config::LineSpacing;
        for size in CONTENT_SIZES {
            let c = ContentMetrics::from_base(f32::from(size));
            let headings = [(BlockKind::H1, c.h1), (BlockKind::H2, c.h2), (BlockKind::H3, c.h3)];
            let gaps = headings.map(|(kind, _)| section_gap(kind, &c));
            assert!(gaps[0] > gaps[1] && gaps[1] > gaps[2] && gaps[2] > 0.);
            for spacing in LineSpacing::ALL {
                for (kind, metric) in headings.into_iter().chain([(BlockKind::Bullet, c.body), (BlockKind::Todo, c.body)]) {
                    let (_, _, top) = row_metrics_with(kind, spacing, &c);
                    assert_eq!(top - section_gap(kind, &c), metric.top_pad + spacing.extra_row_pad());
                }
            }
            assert_eq!(section_gap(BlockKind::Bullet, &c), 0.);
            assert_eq!(section_gap(BlockKind::Todo, &c), 0.);
        }
    }

    #[test]
    fn disclosure_interrupts_only_the_nearest_spine_inside_the_first_line() {
        let mut theme = Theme::light();
        for size in CONTENT_SIZES {
            theme.content = ContentMetrics::from_base(f32::from(size));
            let (_, _, glyph) = fold_chevron_geometry(PAD_X, &theme.content);
            for metric in [theme.content.body, theme.content.h1, theme.content.code] {
                let (start, end) = disclosure_gap(metric.top_pad, metric.line_height, glyph);
                assert!(start >= metric.top_pad && end <= metric.top_pad + metric.line_height);
                assert_eq!(start + end, 2. * metric.top_pad + metric.line_height);
                let gap = Some((start, end));
                let grid = OutlineGrid::new(320., &theme.content);
                assert_eq!(indent_guides(0, grid, theme, gap, None, None).count(), 0);
                assert_eq!(indent_guides(3, grid, theme, None, None, None).count(), 3);
                assert_eq!(indent_guides(3, grid, theme, gap, None, None).count(), 4);
                assert_eq!(indent_guides(3, grid, theme, gap, Some(end), None).count(), 5);
            }
        }
    }

    #[test]
    fn mirror_annotation_leaves_the_marker_unread_pip_and_text_clear() {
        use flowie_ui::config::LineSpacing;
        for size in CONTENT_SIZES {
            let content = ContentMetrics::from_base(f32::from(size));
            let width = outline_marker_width(&content);
            for spacing in LineSpacing::ALL {
                let h = spacing.scale_line_h(content.body.line_height);
                assert!(!shows_side_mirror(BlockKind::Bullet, true));
                for kind in [BlockKind::Todo, BlockKind::Numbered, BlockKind::Paragraph] {
                    assert!(!shows_side_mirror(kind, false));
                    assert!(shows_side_mirror(kind, true));
                    let (left, top, side) = mirror_annotation_geometry(width, h);
                    assert_eq!((left - width, width + OUTLINE_MARKER_GAP - left - side), (1., 1.));
                    let unread_bottom = h * 0.5 - 9. + 7.;
                    assert!(top >= unread_bottom + 2. && top + side <= h);
                }
            }
        }
    }

    #[test]
    fn domain_kind_maps_to_expected_outline_dot_and_content_styles() {
        assert_eq!(dot_style_for_kind(BlockKind::H1, false, false, false, false).size, 9.);
        assert_eq!(dot_style_for_kind(BlockKind::H2, false, false, false, false).size, 8.);
        assert_eq!(dot_style_for_kind(BlockKind::H3, false, false, false, false).size, 7.);
        assert!(dot_style_for_kind(BlockKind::H1, false, false, false, false).primary_ink);
        assert!(!dot_style_for_kind(BlockKind::Bullet, false, false, false, false).primary_ink);
        assert!(dot_style_for_kind(BlockKind::Quote, false, false, false, false).hover_only);
        assert!(!dot_style_for_kind(BlockKind::Quote, true, false, false, false).hover_only);
        assert!(!dot_style_for_kind(BlockKind::Quote, false, true, false, false).hover_only);
        assert!(!dot_style_for_kind(BlockKind::Bullet, false, false, false, false).hover_only);

        let quote = row_content_style(BlockKind::Quote, 15., 22.);
        assert!(quote.quote_bar && !quote.bold && !quote.heading && !quote.code_surface);
        let code = row_content_style(BlockKind::Code, 13., 20.);
        assert!(code.code_surface && !code.bold && !code.heading && !code.quote_bar);
        let h1 = row_content_style(BlockKind::H1, 24., 32.);
        assert!(h1.bold && h1.heading && !h1.quote_bar && !h1.code_surface);
    }

    #[test]
    fn fold_target_stays_in_the_gutter_at_every_outline_size() {
        for size in CONTENT_SIZES {
            let content = ContentMetrics::from_base(f32::from(size));
            let grid = OutlineGrid::new(320., &content);
            for depth in [0, 1, 8] {
                let marker_left = grid.left(depth);
                let (left, width, glyph) = fold_chevron_geometry(marker_left, &content);
                assert!(left >= 0., "clipped at {size}px, depth {depth}");
                assert_eq!(marker_left - (left + width), 2., "gap at {size}px, depth {depth}");
                assert!(glyph <= width, "glyph overflows at {size}px");
            }
        }
    }
}
