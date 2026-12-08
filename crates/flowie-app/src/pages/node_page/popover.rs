//! Floating popover inside `NodePage`: references, truncated path levels,
//! internal link hover previews, and imported-root source hints.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use flowie_core::tree::{NodeId, ROOT};
use gpui::{
    anchored, deferred, div, point, prelude::*, px, AnyElement, Context, MouseButton, MouseDownEvent, Pixels, Point, SharedString,
    Stateful, Task, Window,
};
use mathglyph::{RecoveryCode, RepairDiagnostic};

use crate::components::{HoverRow, Popover, ScrollArea};
use crate::i18n::t;
use crate::ui::icons::icon;
use crate::ui::theme::ActiveTheme;

use super::backlinks::{BacklinkListOpts, POPOVER_SNIPPET_CHARS};
use super::{NodePage, Target};

const HOVER_OPEN: Duration = Duration::from_millis(280);
const MATH_HOVER_OPEN: Duration = Duration::from_millis(140);
const HOVER_CLOSE: Duration = Duration::from_millis(220);
const LINK_PREVIEW_CHILDREN: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MathErrorTarget {
    pub node: NodeId,
    pub note: bool,
    /// Byte offset in the bullet's raw text/note where inner formula `source` starts (after `$` or `$$`).
    pub source_offset: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PopoverKind {
    References(NodeId),
    Path(Vec<NodeId>),
    Link(NodeId),
    Import(NodeId),
    MathError {
        anchor_node: Option<NodeId>,
        edit_jump: Option<MathErrorTarget>,
        source: SharedString,
        display: bool,
        diagnostics: Arc<[RepairDiagnostic]>,
        hard_error: Option<SharedString>,
    },
}

struct Open {
    kind: PopoverKind,
    at: Point<Pixels>,
    pinned: bool,
    over_anchor: bool,
    over_popup: bool,
}

#[derive(Default)]
pub struct PopoverState {
    open: Option<Open>,
    timer: Option<Task<()>>,
    closed_by: Option<(PopoverKind, Point<Pixels>)>,
    pending: Option<PopoverKind>,
}

impl flowie_editor::reconcile::NamesBullets for PopoverState {
    fn close_if_gone(&mut self, live: &dyn Fn(NodeId) -> bool) {
        self.close_if_gone(live);
    }
}

impl PopoverState {
    pub fn close(&mut self) -> bool {
        self.timer = None;
        self.open.take().is_some()
    }

    pub fn is_open(&self, kind: &PopoverKind) -> bool {
        self.open.as_ref().is_some_and(|o| &o.kind == kind)
    }

    pub fn any_open(&self) -> bool {
        self.open.is_some()
    }

    #[cfg(any(test, feature = "debug-api"))]
    pub fn shot_open(&mut self, kind: PopoverKind, at: Point<Pixels>) {
        self.timer = None;
        self.pending = None;
        self.open = Some(Open { kind, at, pinned: true, over_anchor: true, over_popup: false });
    }

    /// Close the open popover (and forget a pending one) when it names a bullet `live` rejects.
    pub fn close_if_gone(&mut self, live: &dyn Fn(NodeId) -> bool) -> bool {
        self.close_if_gone_split(live, live)
    }

    /// Like [`Self::close_if_gone`], using `live_link` for `PopoverKind::Link` so compact pages
    /// can keep internal-link previews referencing a separate read-only session.
    pub fn close_if_gone_split(&mut self, live_local: &dyn Fn(NodeId) -> bool, live_link: &dyn Fn(NodeId) -> bool) -> bool {
        let names_gone = |kind: &PopoverKind| match kind {
            PopoverKind::Link(id) => !live_link(*id),
            PopoverKind::References(id) | PopoverKind::Import(id) => !live_local(*id),
            PopoverKind::Path(ids) => ids.iter().any(|id| !live_local(*id)),
            PopoverKind::MathError { anchor_node: Some(id), .. } => !live_local(*id),
            PopoverKind::MathError { anchor_node: None, .. } => false,
        };
        if self.pending.as_ref().is_some_and(names_gone) {
            self.pending = None;
            self.timer = None;
        }
        if self.open.as_ref().is_some_and(|o| names_gone(&o.kind)) {
            return self.close();
        }
        false
    }
}

impl NodePage {
    pub fn popover_anchor(&self, el: Stateful<gpui::Div>, kind: PopoverKind, press: bool, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let el = if press {
            let kind = kind.clone();
            el.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let p = &mut this.popover;
                    let toggled_off = p.closed_by.take().is_some_and(|(k, at)| k == kind && at == ev.position);
                    let pinned_here = p.open.as_ref().is_some_and(|o| o.kind == kind && o.pinned);
                    p.timer = None;
                    p.open = (!toggled_off && !pinned_here).then(|| Open {
                        kind: kind.clone(),
                        at: ev.position,
                        pinned: true,
                        over_anchor: true,
                        over_popup: false,
                    });
                    cx.notify();
                }),
            )
        } else {
            el
        };
        el.on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
            let p = &mut this.popover;
            if *hovered {
                // Keep an inner math-warning icon from being overridden by a wrapping backlink anchor.
                if !matches!(kind, PopoverKind::MathError { .. })
                    && (matches!(p.pending, Some(PopoverKind::MathError { .. }))
                        || p.open.as_ref().is_some_and(|o| o.over_anchor && matches!(o.kind, PopoverKind::MathError { .. })))
                {
                    return;
                }
                if let Some(o) = p.open.as_mut().filter(|o| o.kind == kind) {
                    o.over_anchor = true;
                    p.timer = None;
                    return;
                }
                if p.open.as_ref().is_some_and(|o| o.pinned) {
                    return;
                }
                let delay = if matches!(kind, PopoverKind::MathError { .. }) { MATH_HOVER_OPEN } else { HOVER_OPEN };
                let (kind, at) = (kind.clone(), window.mouse_position());
                p.pending = Some(kind.clone());
                p.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    this.update(cx, |this, cx| {
                        this.popover.timer = None;
                        this.popover.pending = None;
                        this.popover_scroll = gpui::ScrollHandle::new();
                        this.popover.open = Some(Open { kind, at, pinned: false, over_anchor: true, over_popup: false });
                        cx.notify();
                    })
                    .ok();
                }));
            } else if let Some(o) = p.open.as_mut().filter(|o| o.kind == kind) {
                o.over_anchor = false;
                this.schedule_popover_close(cx);
            } else if p.pending.as_ref() == Some(&kind) {
                p.pending = None;
                p.timer = None;
            }
        }))
    }

    pub fn popover_hover_at(&mut self, kind: Option<PopoverKind>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let p = &mut self.popover;
        let Some(kind) = kind else {
            if p.pending.as_ref().is_some_and(|k| matches!(k, PopoverKind::Link(_))) {
                p.pending = None;
                p.timer = None;
            }
            if let Some(o) = p.open.as_mut().filter(|o| !o.pinned && o.over_anchor && matches!(o.kind, PopoverKind::Link(_))) {
                o.over_anchor = false;
                self.schedule_popover_close(cx);
            }
            return;
        };
        if let Some(o) = p.open.as_mut().filter(|o| o.kind == kind) {
            if !o.over_anchor {
                o.over_anchor = true;
                p.timer = None;
            }
            return;
        }
        if p.open.as_ref().is_some_and(|o| o.pinned) || p.pending.as_ref() == Some(&kind) {
            return;
        }
        p.pending = Some(kind.clone());
        p.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_OPEN).await;
            this.update(cx, |this, cx| {
                this.popover.timer = None;
                this.popover.pending = None;
                this.popover_scroll = gpui::ScrollHandle::new();
                this.popover.open = Some(Open { kind, at, pinned: false, over_anchor: true, over_popup: false });
                cx.notify();
            })
            .ok();
        }));
    }

    fn schedule_popover_close(&mut self, cx: &mut Context<Self>) {
        if self.popover.open.as_ref().is_none_or(|o| o.pinned) {
            return;
        }
        self.popover.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_CLOSE).await;
            this.update(cx, |this, cx| {
                let p = &mut this.popover;
                p.timer = None;
                if p.open.as_ref().is_some_and(|o| !o.pinned && !o.over_anchor && !o.over_popup) {
                    p.open = None;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    pub fn render_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let o = self.popover.open.as_ref()?;
        let (kind, at) = (o.kind.clone(), o.at);
        let theme = cx.theme();
        let body: Vec<AnyElement> = match &kind {
            PopoverKind::References(id) => {
                let target_src = *id;
                let ids: Vec<NodeId> = self.session.read(cx).ws.tree.links_to(target_src).collect();
                if ids.is_empty() {
                    return None;
                }
                let mut out = vec![div()
                    .pb_1()
                    .px_2()
                    .text_color(theme.colors.muted)
                    .child(t!("outline.link_count", count = ids.len()))
                    .into_any_element()];
                out.extend(self.render_backlink_groups(
                    &ids,
                    BacklinkListOpts {
                        target: Some(target_src),
                        mirror: false,
                        max_chars: POPOVER_SNIPPET_CHARS,
                        path_width: 384.,
                        content_width: 400.,
                        popovers: false,
                        in_popover: true,
                    },
                    window,
                    cx,
                ));
                out
            }
            PopoverKind::Import(id) => {
                let label = self.session.read(cx).unread_label(*id)?;
                vec![div().px_2().py_1().text_color(theme.colors.text).child(label).into_any_element()]
            }
            PopoverKind::Path(ids) => {
                let items: Vec<(NodeId, String)> = {
                    let s = self.session.read(cx);
                    ids.iter().filter(|id| **id == ROOT || s.ws.tree.contains(**id)).map(|&id| (id, s.crumb_label(id))).collect()
                };
                items
                    .into_iter()
                    .map(|(id, label)| {
                        HoverRow::new(("popover-crumb", id.as_usize()))
                            .px_2()
                            .py_1()
                            .hover_text_color(theme.colors.link)
                            .child(div().min_w_0().w_full().child(label))
                            .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| this.zoom_to(id, window, cx)))
                            .into_any_element()
                    })
                    .collect()
            }
            PopoverKind::Link(id) => {
                let id = *id;
                let preview = {
                    let s = self.session.read(cx);
                    s.ws.tree.contains(id).then(|| {
                        let (text, note) = s.plain_text_and_note(id);
                        let src = s.ws.tree.source(id);
                        let kids: Vec<String> =
                            s.ws.tree.children(src).iter().take(LINK_PREVIEW_CHILDREN).map(|&k| s.crumb_label(k)).collect();
                        let more = s.ws.tree.children(src).len() > LINK_PREVIEW_CHILDREN;
                        (text, note, kids, more)
                    })
                };
                let Some((text, note, kids, more)) = preview else {
                    return Some(self.finish_popover(
                        vec![div().p_2().text_color(theme.colors.muted).child(t!("toast.bullet_deleted")).into_any_element()],
                        at,
                        window,
                        cx,
                    ));
                };
                let mut row = HoverRow::new(("popover-link", id.as_usize()))
                    .py_2()
                    .px_2()
                    .child(self.render_path(id, 392., false, window, cx))
                    .child(div().text_color(theme.colors.text).child(text))
                    .when(!note.is_empty(), |d| d.child(div().text_color(theme.colors.muted).child(note)));
                for k in kids {
                    row = row.child(div().pl_2().text_color(theme.colors.muted).child(format!("• {k}")));
                }
                if more {
                    row = row.child(div().pl_2().text_color(theme.colors.muted).child("…"));
                }
                vec![row
                    .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| this.open_internal_link(id, window, cx)))
                    .into_any_element()]
            }
            PopoverKind::MathError { anchor_node: _, edit_jump, source, display: _, diagnostics, hard_error } => {
                let is_hard = hard_error.is_some();
                let tone = if is_hard { theme.colors.danger } else { theme.colors.orange };
                let title = if is_hard {
                    t!("outline.math_error_title").to_string()
                } else {
                    t!("outline.math_warning_title", count = diagnostics.len())
                };
                let can_jump = edit_jump.is_some() && !self.reading_mode;

                let mut header = div().px_2().py_1().flex().items_center().justify_between().gap_2().child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .child(icon("triangle-alert", 13.0 * theme.ui_scale, tone))
                        .child(div().text_size(theme.font_size.caption).text_color(theme.colors.text).child(title)),
                );
                if can_jump {
                    header = header.child(
                        div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(t!("outline.math_jump_to_source")),
                    );
                }

                let mut out = vec![header.into_any_element()];
                if let Some(err) = hard_error {
                    let preview_src = match source.char_indices().nth(120) {
                        Some((byte_idx, _)) => format!("{}…", sanitize_excerpt_newlines(&source[..byte_idx])),
                        None => sanitize_excerpt_newlines(source),
                    };
                    out.push(
                        div()
                            .px_2()
                            .py_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div().font_family(theme.fonts.mono).text_size(theme.font_size.caption).text_color(tone).child(err.clone()),
                            )
                            .when(!preview_src.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px_2()
                                        .py_1()
                                        .rounded(theme.radius.sm)
                                        .bg(theme.colors.code_bg)
                                        .font_family(theme.fonts.mono)
                                        .text_size(theme.font_size.caption)
                                        .text_color(theme.colors.muted)
                                        .child(preview_src),
                                )
                            })
                            .into_any_element(),
                    );
                } else {
                    for (ix, diag) in diagnostics.iter().enumerate() {
                        let (line, col, before, highlighted, after) = format_diagnostic_excerpt(source, &diag.span);
                        let loc = format!("{} · {}", diag.code.code(), t!("outline.math_pos", line = line, col = col));
                        let msg = format!("ParseError: {}", diag.message);
                        let snippet = div()
                            .w_full()
                            .px_2()
                            .py_1()
                            .rounded(theme.radius.sm)
                            .bg(theme.colors.code_bg)
                            .font_family(theme.fonts.mono)
                            .text_size(theme.font_size.caption)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .when(!before.is_empty(), |d| d.child(div().text_color(theme.colors.muted).child(before)))
                            .child(
                                div()
                                    .px(px(2.))
                                    .rounded(px(2.))
                                    .bg(theme.colors.danger.opacity(0.16))
                                    .text_color(theme.colors.danger)
                                    .child(highlighted),
                            )
                            .when(!after.is_empty(), |d| d.child(div().text_color(theme.colors.muted).child(after)));

                        let item_body = div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(theme.font_size.caption)
                                            .text_color(theme.colors.text)
                                            .child(recovery_code_label(diag.code)),
                                    )
                                    .child(div().flex_none().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(loc)),
                            )
                            .child(div().font_family(theme.fonts.mono).text_size(theme.font_size.caption).text_color(tone).child(msg))
                            .child(snippet);

                        if can_jump {
                            let jump = edit_jump.expect("checked above");
                            let diag_span = diag.span.clone();
                            out.push(
                                HoverRow::new(("popover-math-diag", ix))
                                    .px_2()
                                    .py_1()
                                    .child(item_body)
                                    .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.jump_to_math_diagnostic(jump, &diag_span, window, cx);
                                    }))
                                    .into_any_element(),
                            );
                        } else {
                            out.push(div().px_2().py_1().child(item_body).into_any_element());
                        }
                    }
                }
                out
            }
        };
        Some(self.finish_popover(body, at, window, cx))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_math_warning_badge(
        &self,
        id_key: impl Into<gpui::ElementId>,
        anchor_node: Option<NodeId>,
        edit_jump: Option<MathErrorTarget>,
        source: SharedString,
        display: bool,
        diagnostics: Arc<[RepairDiagnostic]>,
        hard_error: Option<SharedString>,
        interactive_popover: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if diagnostics.is_empty() && hard_error.is_none() {
            return None;
        }
        let theme = cx.theme();
        let tone = if hard_error.is_some() { theme.colors.danger } else { theme.colors.orange };
        let btn =
            div().id(id_key).flex_none().flex().items_center().justify_center().px(px(3.)).py(px(2.)).rounded(theme.radius.sm).child(icon(
                "triangle-alert",
                12.0 * theme.ui_scale,
                tone,
            ));
        if interactive_popover {
            let btn = btn.cursor_pointer().hover(move |s| s.bg(tone.opacity(0.14)));
            let kind = PopoverKind::MathError { anchor_node, edit_jump, source, display, diagnostics, hard_error };
            Some(self.popover_anchor(btn, kind, true, cx).into_any_element())
        } else {
            Some(btn.into_any_element())
        }
    }

    pub(super) fn jump_to_math_diagnostic(
        &mut self,
        jump: MathErrorTarget,
        diag_span: &Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.popover.close();
        if self.reading_mode {
            cx.notify();
            return;
        }
        let sel = {
            let s = self.session.read(cx);
            if !s.ws.tree.contains(jump.node) {
                cx.notify();
                return;
            }
            let content = s.ws.tree.content(jump.node);
            let raw = if jump.note { &content.note } else { &content.text };
            let start = raw.floor_char_boundary((jump.source_offset.saturating_add(diag_span.start)).min(raw.len()));
            let end = raw.floor_char_boundary((jump.source_offset.saturating_add(diag_span.end)).min(raw.len()).max(start));
            start..end
        };
        let target_field = if jump.note { Target::Note(jump.node) } else { Target::Text(jump.node) };
        self.begin_edit(target_field, sel.start, false, cx);
        if let Some(e) = self.edit.as_mut() {
            e.sel = sel;
            e.reversed = false;
            e.marked = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn finish_popover(&self, body: Vec<AnyElement>, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let width = px(440.).min(window.viewport_size().width - px(32.));
        let card = Popover::new("popover")
            .w(width)
            .p_1()
            .line_height(px(20.))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if let Some(o) = this.popover.open.as_mut() {
                    o.over_popup = *hovered;
                    if *hovered {
                        this.popover.timer = None;
                    } else {
                        this.schedule_popover_close(cx);
                    }
                }
            }))
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                if let Some(o) = this.popover.open.take() {
                    this.popover.timer = None;
                    this.popover.closed_by = Some((o.kind, ev.position));
                    cx.notify();
                }
            }))
            .child(ScrollArea::new(
                "popover-bar",
                &self.popover_scroll,
                div().id("popover-scroll").max_h(px(340.)).overflow_y_scroll().track_scroll(&self.popover_scroll).p_1().children(body),
            ));
        deferred(anchored().position(at + point(px(-10.), px(14.))).snap_to_window_with_margin(px(8.)).child(card))
            .with_priority(2)
            .into_any_element()
    }
}

pub(super) fn recovery_code_label(code: RecoveryCode) -> &'static str {
    match code {
        RecoveryCode::UnclosedBrace => t!("outline.math_recovery.unclosed_brace"),
        RecoveryCode::UnmatchedCloseBrace => t!("outline.math_recovery.unmatched_close_brace"),
        RecoveryCode::MissingCommandArg => t!("outline.math_recovery.missing_arg"),
        RecoveryCode::UnknownCommand => t!("outline.math_recovery.unknown_command"),
        RecoveryCode::ModeIncompatible => t!("outline.math_recovery.mode_incompatible"),
        RecoveryCode::InvalidScript => t!("outline.math_recovery.invalid_script"),
        RecoveryCode::UnclosedLeftDelim => t!("outline.math_recovery.unclosed_left_delim"),
        RecoveryCode::UnmatchedRightDelim => t!("outline.math_recovery.unmatched_right_delim"),
        RecoveryCode::UnclosedEnvironment => t!("outline.math_recovery.unclosed_env"),
        RecoveryCode::TableStructure => t!("outline.math_recovery.table_structure"),
        RecoveryCode::MisplacedModifier => t!("outline.math_recovery.misplaced_modifier"),
        RecoveryCode::SurgicalFallback => t!("outline.math_recovery.fallback"),
    }
}

fn sanitize_excerpt_newlines(raw: &str) -> String {
    raw.replace("\r\n", "↵").replace(['\n', '\r'], "↵")
}

/// Returns `(line_1based, col_1based, before, highlighted, after)` for a diagnostic byte `span`.
pub(super) fn format_diagnostic_excerpt(source: &str, span: &Range<usize>) -> (usize, usize, String, String, String) {
    let start = source.floor_char_boundary(span.start.min(source.len()));
    let end = source.floor_char_boundary(span.end.min(source.len()).max(start));
    let before_all = &source[..start];
    let line = 1 + before_all.bytes().filter(|&b| b == b'\n').count();
    let line_start = before_all.rfind('\n').map_or(0, |i| i + 1);
    let col = 1 + source[line_start..start].chars().count();

    let before_chars = before_all.chars().count();
    let before = if before_chars > 24 {
        let skip = before_chars - 24;
        let byte_idx = before_all.char_indices().nth(skip).map_or(0, |(i, _)| i);
        format!("…{}", sanitize_excerpt_newlines(&before_all[byte_idx..]))
    } else {
        sanitize_excerpt_newlines(before_all)
    };

    let after_all = &source[end..];
    let after = match after_all.char_indices().nth(24) {
        Some((byte_idx, _)) => format!("{}…", sanitize_excerpt_newlines(&after_all[..byte_idx])),
        None => sanitize_excerpt_newlines(after_all),
    };

    let highlighted = if start == end {
        "‸".to_string()
    } else {
        let mid = &source[start..end];
        match mid.char_indices().nth(32) {
            Some((byte_idx, _)) => format!("{}…", sanitize_excerpt_newlines(&mid[..byte_idx])),
            None => sanitize_excerpt_newlines(mid),
        }
    };

    (line, col, before, highlighted, after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_excerpt_handles_eof_multiline_and_cjk_boundaries() {
        // Empty span at EOF highlights insertion caret without panicking.
        let src = r"\frac{a}{b";
        let (line, col, before, highlighted, after) = format_diagnostic_excerpt(src, &(src.len()..src.len()));
        assert_eq!((line, col), (1, 11));
        assert_eq!(before, r"\frac{a}{b");
        assert_eq!(highlighted, "‸");
        assert!(after.is_empty());

        // Multi-line aligned formula computes 2nd line column and replaces newlines with `↵`.
        let multi = "\\begin{aligned}\nx + & \\frac{1\n\\end{aligned}";
        let span_start = multi.find("\\frac").unwrap();
        let (line, col, before, highlighted, after) = format_diagnostic_excerpt(multi, &(span_start..span_start + 7));
        assert_eq!((line, col), (2, 7));
        assert!(before.contains("aligned}↵x + & "));
        assert_eq!(highlighted, "\\frac{1");
        assert!(after.starts_with("↵\\end{aligned}"));

        // Non-char-boundary offsets inside CJK text safely clamp without panicking.
        let cjk = "这一段前缀文字的长度已经远远超过了二十四个字符限制的公式文本😀+中文这一段后缀文字的长度同样远远超过了二十四个字符限制以验证截断";
        let mid_start = cjk.find('😀').unwrap() + 1;
        let mid_end = cjk.find('中').unwrap() + 1;
        let (line, col, before, highlighted, after) = format_diagnostic_excerpt(cjk, &(mid_start..mid_end));
        assert_eq!(line, 1);
        assert!(col > 24);
        assert!(before.starts_with('…'));
        assert!(!highlighted.is_empty());
        assert!(after.ends_with('…'));
        assert!(!after.contains('\n'));
    }
}
