//! Shared backlinks grouping, multi-line rich footer rendering with collapse/hover,
//! and link-centered snippets for the references popover.

use std::collections::{HashMap, HashSet};

use flowie_core::{BlockKind, NodeId, ROOT};
use gpui::{div, prelude::*, px, AnyElement, Context, MouseButton, StyledText, TextRun, Window};
use mathglyph::math;
use scrollmap::wrap_lines;

use flowie_ui::i18n::t;
use flowie_ui::text::editor::PilledText;
use flowie_ui::text::rich::{self, Click, Piece, MATH_SCALE};
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::{ActiveTheme, ContentMetrics, Theme, DEFAULT_CONTENT_SIZE};

use super::popover::PopoverKind;
use super::{NodePage, HEAD};

pub(super) const POPOVER_SNIPPET_CHARS: usize = 180;
const FOOTER_MAX_LINES: usize = 4;
const BACKLINK_FONT_SIZE: f32 = 13.;
const BACKLINK_LINE_H: f32 = 20.;
const MAX_BACKLINK_DEPTH: usize = 16;

use flowie_editor::backlinks::{backlink_source_raw, extract_snippet, group_by_parent, Snippet};

fn estimate_wrapped_lines(display_text: &str, avail_width: f32, font: &gpui::Font, window: &Window) -> usize {
    if display_text.is_empty() {
        return 1;
    }
    let system = window.text_system();
    let font_id = system.resolve_font(font);
    let mut glyphs: HashMap<char, f32> = HashMap::new();
    wrap_lines(display_text, avail_width.max(120.), |ch| {
        *glyphs
            .entry(ch)
            .or_insert_with(|| system.advance(font_id, px(BACKLINK_FONT_SIZE), ch).map_or(BACKLINK_FONT_SIZE * 0.5, |a| f32::from(a.width)))
    })
}

fn render_snippet_text(snippet: Snippet, theme: Theme, window: &Window) -> AnyElement {
    let font = window.text_style().font();
    if snippet.text.is_empty() {
        return div().flex_1().min_w_0().text_color(theme.colors.muted).child(t!("common.untitled")).into_any_element();
    }
    let base_color = theme.colors.text;
    let total_len = snippet.text.len();
    let runs = match snippet.highlight {
        Some(r) if r.start < r.end && r.end <= total_len => {
            let mut runs = Vec::with_capacity(3);
            if r.start > 0 {
                runs.push(TextRun {
                    len: r.start,
                    font: font.clone(),
                    color: base_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }
            runs.push(TextRun {
                len: r.end - r.start,
                font: font.clone(),
                color: theme.colors.link,
                background_color: Some(theme.colors.link.opacity(0.08)),
                underline: None,
                strikethrough: None,
            });
            if r.end < total_len {
                runs.push(TextRun {
                    len: total_len - r.end,
                    font,
                    color: base_color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
            }
            runs
        }
        _ => vec![TextRun { len: total_len, font, color: base_color, background_color: None, underline: None, strikethrough: None }],
    };
    div().w_full().min_w_0().max_h(px(60.)).overflow_hidden().child(StyledText::new(snippet.text).with_runs(runs)).into_any_element()
}

#[derive(Clone, Copy)]
pub(super) struct BacklinkListOpts {
    pub target: Option<NodeId>,
    pub mirror: bool,
    pub max_chars: usize,
    pub path_width: f32,
    pub content_width: f32,
    pub popovers: bool,
    pub in_popover: bool,
}

impl NodePage {
    /// Toggle inline child expansion for `id` inside backlinks without mutating `Tree`.
    pub fn toggle_backlink_expanded(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.expanded_backlinks.remove(&id) {
            let has_kids = {
                let s = self.session.read(cx);
                s.ws.tree.contains(id) && s.ws.tree.has_children(s.ws.tree.source(id))
            };
            if has_kids {
                self.expanded_backlinks.insert(id);
            }
        }
        self.invalidate_footer_height();
        cx.notify();
    }

    /// Toggle multi-line text expansion for a long backlink item in the page footer.
    pub fn toggle_backlink_text_expanded(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.expanded_backlink_texts.remove(&id) && self.session.read(cx).ws.tree.contains(id) {
            self.expanded_backlink_texts.insert(id);
        }
        self.invalidate_footer_height();
        cx.notify();
    }

    pub(super) fn invalidate_footer_height(&mut self) {
        self.heights.edges.1 = None;
        self.heights.bounds_stale = true;
        let footer_ix = self.model.display.len() + HEAD;
        if footer_ix < self.list.item_count() {
            self.list.remeasure_items(footer_ix..footer_ix + 1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_footer_backlink_body(
        &self,
        src_id: NodeId,
        raw: &str,
        code: bool,
        completed: bool,
        target: Option<NodeId>,
        avail_w: f32,
        text_expanded: bool,
        popovers: bool,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, bool) {
        if raw.trim().is_empty() {
            return (div().w_full().min_w_0().text_color(theme.colors.muted).child(t!("common.untitled")).into_any_element(), false);
        }
        let mut font = window.text_style().font();
        font.family = theme.fonts.content.into();
        let color = if completed { theme.colors.muted } else { theme.colors.text };
        let terms = self.model.highlight_terms.clone();
        let style = rich::Style { theme: &theme, font: font.clone(), color, completed, highlights: &terms, code, overdue_before: None };
        let (mut pieces, _) = rich::build_display(raw, &style);

        let mut plain_measure = String::new();
        for piece in &mut pieces {
            match piece {
                Piece::Text { text, clicks, pills, .. } => {
                    plain_measure.push_str(text);
                    if let Some(want) = target {
                        for (click_range, click) in clicks.iter() {
                            if matches!(click, Click::Node(n) if *n == want) {
                                for pill in pills.iter_mut() {
                                    if pill.disp_range.start < click_range.end
                                        && click_range.start < pill.disp_range.end
                                        && pill.bg != theme.colors.search_hit
                                    {
                                        pill.bg = theme.colors.link.opacity(0.18);
                                    }
                                }
                            }
                        }
                    }
                }
                Piece::Math { source, display, .. } => {
                    if *display {
                        plain_measure.push('\n');
                        plain_measure.push_str(source);
                        plain_measure.push('\n');
                    } else {
                        plain_measure.push('$');
                        plain_measure.push_str(source);
                        plain_measure.push('$');
                    }
                }
            }
        }

        let overflows = estimate_wrapped_lines(&plain_measure, avail_w, &font, window) > FOOTER_MAX_LINES;
        let has_math = pieces.iter().any(|p| matches!(p, Piece::Math { .. }));
        let body = if !has_math {
            match pieces.into_iter().next() {
                Some(Piece::Text { text, runs, pills, .. }) => {
                    div().w_full().min_w_0().child(PilledText::new(text, runs, pills, theme.radius.sm))
                }
                _ => div().w_full().min_w_0().text_color(theme.colors.muted).child(t!("common.untitled")),
            }
        } else {
            let mfs = BACKLINK_FONT_SIZE * MATH_SCALE;
            let mut inline_children: Vec<AnyElement> = Vec::new();
            for piece in pieces {
                match piece {
                    Piece::Text { text, runs, pills, .. } => {
                        for tok in rich::tokens_preserving_pills(&text, &pills) {
                            let s = text[tok.clone()].to_string();
                            let r = rich::slice_runs(&runs, tok.clone());
                            let p = rich::slice_pills(&pills, tok);
                            inline_children
                                .push(div().h(px(BACKLINK_LINE_H)).child(PilledText::new(s, r, p, theme.radius.sm)).into_any_element());
                        }
                    }
                    Piece::Math { source, display, raw_range, layout, diagnostics } => {
                        let (laid, diagnostics) = match layout {
                            Some(l) => (Ok(l), diagnostics),
                            None => match rich::layout_math_tolerant(&source, display) {
                                Ok(tol) => (Ok(tol.layout), tol.diagnostics),
                                Err(e) => (Err(e), std::sync::Arc::from([])),
                            },
                        };
                        let hard_error = laid.as_ref().err().map(|e| gpui::SharedString::from(e.clone()));
                        let warn_badge = self.render_math_warning_badge(
                            ("backlink-math-warn", src_id.as_usize() ^ raw_range.start),
                            Some(src_id),
                            source.clone(),
                            display,
                            diagnostics,
                            hard_error,
                            popovers,
                            cx,
                        );
                        let m = math(source, display).font_size(px(mfs)).color(color).with_layout(laid);
                        if display {
                            inline_children.push(
                                div().w_full().flex().items_center().gap(px(6.)).py_1().child(m).children(warn_badge).into_any_element(),
                            );
                        } else if let Some(badge) = warn_badge {
                            inline_children
                                .push(div().px(px(1.)).flex().items_center().gap(px(1.)).child(m).child(badge).into_any_element());
                        } else {
                            inline_children.push(div().px(px(1.)).child(m).into_any_element());
                        }
                    }
                }
            }
            div().w_full().min_w_0().flex().flex_wrap().items_end().children(inline_children)
        };

        let clamped =
            if overflows && !text_expanded { body.max_h(px(FOOTER_MAX_LINES as f32 * BACKLINK_LINE_H)).overflow_hidden() } else { body };
        (clamped.into_any_element(), overflows)
    }

    pub(super) fn render_backlink_groups(
        &self,
        ids: &[NodeId],
        opts: BacklinkListOpts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = cx.theme();
        let groups = {
            let s = self.session.read(cx);
            group_by_parent(&s.ws.tree, ids)
        };
        let mut out = Vec::with_capacity(groups.len());
        for group in groups {
            let header = self.render_parent_path(group.parent, opts.path_width, opts.popovers, theme.font_size.caption, window, cx);
            let mut rows = Vec::with_capacity(group.items.len());
            for id in group.items {
                let mut visited = HashSet::new();
                rows.push(self.render_backlink_item(id, 0, opts, &mut visited, window, cx));
            }
            out.push(div().flex().flex_col().gap(px(2.)).pt_2().pb_1().child(div().px_1().child(header)).children(rows).into_any_element());
        }
        out
    }

    fn render_backlink_item(
        &self,
        id: NodeId,
        depth: usize,
        opts: BacklinkListOpts,
        visited: &mut HashSet<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (src_id, source_raw, snippet, is_code, is_mirror, completed, has_kids, folded_kids, children) = {
            let s = self.session.read(cx);
            let node = s.ws.tree.node(id);
            let src_id = s.ws.tree.source(id);
            let src = s.ws.tree.node(src_id);
            let source_raw = backlink_source_raw(&src.text, &src.note, opts.target).to_string();
            let snippet = if opts.in_popover {
                extract_snippet(&src.text, &src.note, opts.target, opts.max_chars)
            } else {
                Snippet { text: String::new(), highlight: None }
            };
            let has_kids = s.ws.tree.has_children(src_id);
            let folded_kids = node.collapsed && has_kids;
            let children = if has_kids && depth < MAX_BACKLINK_DEPTH && self.expanded_backlinks.contains(&id) {
                s.ws.tree.children(src_id).to_vec()
            } else {
                Vec::new()
            };
            (
                src_id,
                source_raw,
                snippet,
                src.kind == BlockKind::Code,
                (depth == 0 && opts.mirror) || node.mirror != ROOT,
                src.completed,
                has_kids,
                folded_kids,
                children,
            )
        };
        let is_expanded = has_kids && self.expanded_backlinks.contains(&id);
        let is_text_expanded = self.expanded_backlink_texts.contains(&id);
        let id_salt = id.as_usize().wrapping_mul(31).wrapping_add(depth).wrapping_add(if opts.mirror { 1_000 } else { 0 });

        let chevron_key = if opts.in_popover { "popover-ref-chevron" } else { "backlink-chevron" };
        let dot_key = if opts.in_popover { "popover-ref-dot" } else { "backlink-dot" };
        let row_key = if opts.in_popover { "popover-ref" } else { "backlink" };
        let text_key = if opts.in_popover { "popover-ref-text" } else { "backlink-text" };

        let chevron = if has_kids {
            div()
                .id((chevron_key, id_salt))
                .flex_none()
                .w(px(16.))
                .h(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(theme.colors.hover))
                .child(flowie_ui::ui::icons::icon(if is_expanded { "chevron-down" } else { "chevron-right" }, 11.0, theme.colors.muted))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_backlink_expanded(id, cx);
                }))
                .into_any_element()
        } else {
            div().flex_none().w(px(16.)).h(px(20.)).into_any_element()
        };

        let dot = div()
            .id((dot_key, id_salt))
            .flex_none()
            .w(px(18.))
            .h(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(crate::page::bullet_dot(theme, &ContentMetrics::from_base(DEFAULT_CONTENT_SIZE), folded_kids, is_mirror, completed))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.zoom_to(id, window, cx);
            }));

        let (body_el, overflows) = if opts.in_popover {
            (render_snippet_text(snippet, theme, window), false)
        } else {
            let avail_w = (opts.content_width - 2. * crate::page::PAD_X - 52. - depth as f32 * 36.).max(120.);
            self.render_footer_backlink_body(
                src_id,
                &source_raw,
                is_code,
                completed,
                opts.target,
                avail_w,
                is_text_expanded,
                opts.popovers,
                theme,
                window,
                cx,
            )
        };
        let mut text_btn = div()
            .id((text_key, id_salt))
            .w_full()
            .min_w_0()
            .cursor_pointer()
            .child(body_el)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.locate_node(id, window, cx)));
        if opts.popovers {
            text_btn = self.popover_anchor(text_btn, PopoverKind::Link(src_id), false, cx);
        }

        let mut text_col = v_flex().flex_1().min_w_0().items_start().child(text_btn);
        if !opts.in_popover && overflows {
            let label = if is_text_expanded { t!("outline.show_less") } else { t!("outline.show_more") };
            text_col = text_col.child(
                div()
                    .id(("backlink-more", id_salt))
                    .mt(px(2.))
                    .px_1()
                    .rounded_sm()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(theme.colors.link)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.colors.hover))
                    .child(label)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_backlink_text_expanded(id, cx);
                    })),
            );
        }

        let row = div()
            .id((row_key, id_salt))
            .flex()
            .items_start()
            .gap(px(4.))
            .w_full()
            .px(px(4.))
            .py(px(3.))
            .rounded(theme.radius.sm)
            .text_size(px(BACKLINK_FONT_SIZE))
            .line_height(px(BACKLINK_LINE_H))
            .hover(|s| s.bg(theme.colors.hover))
            .child(chevron)
            .child(dot)
            .child(text_col);

        if children.is_empty() || !visited.insert(src_id) {
            return row.into_any_element();
        }
        let child_els: Vec<AnyElement> =
            children.into_iter().map(|child_id| self.render_backlink_item(child_id, depth + 1, opts, visited, window, cx)).collect();
        visited.remove(&src_id);

        div()
            .flex()
            .flex_col()
            .w_full()
            .child(row)
            .child(
                div()
                    .ml(px(32.5))
                    .pl(px(3.5))
                    .border_l_1()
                    .border_color(theme.colors.guide)
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(child_els),
            )
            .into_any_element()
    }
}
