//! Floating annotation popover chrome for outline pages (`flowie-ui`).
//!
//! Covers viewport-aware [`AnnotationFrame`] placement, the scrollable floating
//! popover shell, path lists, internal-link previews, import badges, math
//! diagnostic cards, and the [`math_warning_badge`] trigger.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    anchored, deferred, div, point, prelude::*, px, Anchor, AnyElement, App, Div, ElementId, FontWeight, MouseButton, MouseDownEvent,
    Pixels, Point, ScrollHandle, SharedString, Size, Stateful, StyledText, TextRun, Window,
};
pub use mathglyph::{RecoveryCode, RepairDiagnostic};

use crate::components::{HoverRow, Popover, ScrollArea};
use crate::i18n::t;
use crate::ui::anim::{MotionAxis, MotionFrame};
use crate::ui::icons::icon;
use crate::ui::theme::ActiveTheme;

pub const ANNOTATION_EDGE: f32 = 8.;
pub const TEXT_INSET: f32 = 8.;

/// The anchor is the actual pointer, not an assumed full-width document.
/// Keep it outside the floating sheet; only the sheet's inner list scrolls.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnnotationFrame {
    pub anchor: Anchor,
    pub position: Point<Pixels>,
    pub width: Pixels,
    pub inset: Pixels,
    pub max_height: Pixels,
    pub body: f32,
    pub line: Pixels,
}

impl AnnotationFrame {
    pub fn measure(view: Size<Pixels>, at: Point<Pixels>, scale: f32) -> Self {
        let edge = px(ANNOTATION_EDGE);
        let inset = px((5. * scale).round());
        let chrome = (inset + px(1.)) * 2.;
        let width = px((440. * scale).round().min(540.)).min((view.width - edge * 2.).max(px(0.)));
        let body = f32::from(width - chrome).max(0.);
        let x = (at.x - inset - px(TEXT_INSET)).min(view.width - edge - width).max(edge);
        let y = at.y.min(view.height - edge).max(edge);
        let above = y - edge;
        let below = view.height - edge - y;
        let gap = px(14.);
        let desired = px((340. * scale).round());
        let upward = below < desired + chrome + gap && above > below;
        let (anchor, y, room) = if upward { (Anchor::BottomLeft, y - gap, above) } else { (Anchor::TopLeft, y + gap, below) };
        let max_height = desired.min((room - chrome - gap).max(px(0.)));
        Self { anchor, position: point(x, y), width, inset, max_height, body, line: px((20. * scale).round()) }
    }

    /// Each ancestor supplies half the left text inset as hit padding.
    pub fn path_width(self) -> f32 {
        (self.body - TEXT_INSET).max(0.)
    }
}

/// User interactions emitted by [`annotation_popover_shell`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnnotationPopoverIntent {
    HoverPopup(bool),
    DismissOutside(Point<Pixels>),
}

/// Standard padded, wrapping line container inside an annotation popover.
pub fn annotation_line() -> Div {
    div().w_full().min_w_0().px(px(TEXT_INSET)).py(px(4.)).whitespace_normal()
}

/// Floating, scrollable annotation popover shell anchored around [`AnnotationFrame`].
pub fn annotation_popover_shell(
    frame: AnnotationFrame,
    scroll: &ScrollHandle,
    body: Vec<AnyElement>,
    on_intent: impl Fn(AnnotationPopoverIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    annotation_popover_shell_with_motion(frame, scroll, body, MotionFrame::SETTLED, on_intent)
}

/// Like [`annotation_popover_shell`], applying sampled Paper entrance [`MotionFrame`].
pub fn annotation_popover_shell_with_motion(
    frame: AnnotationFrame,
    scroll: &ScrollHandle,
    body: Vec<AnyElement>,
    motion: MotionFrame,
    on_intent: impl Fn(AnnotationPopoverIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let emit = Rc::new(on_intent);
    let on_hover = emit.clone();
    let on_dismiss = emit;
    let axis = if matches!(frame.anchor, Anchor::BottomLeft) { MotionAxis::YUp } else { MotionAxis::YDown };
    let card = Popover::new("popover")
        .motion(motion, axis)
        .w(frame.width)
        .p(frame.inset)
        .line_height(frame.line)
        .whitespace_normal()
        .on_hover(move |hovered: &bool, window, cx| on_hover(AnnotationPopoverIntent::HoverPopup(*hovered), window, cx))
        .on_mouse_down_out(move |ev: &MouseDownEvent, window, cx| {
            on_dismiss(AnnotationPopoverIntent::DismissOutside(ev.position), window, cx)
        })
        .child(ScrollArea::new(
            "popover-bar",
            scroll,
            div().id("popover-scroll").w_full().min_w_0().max_h(frame.max_height).overflow_y_scroll().track_scroll(scroll).children(body),
        ));
    deferred(anchored().anchor(frame.anchor).position(frame.position).snap_to_window_with_margin(px(ANNOTATION_EDGE)).child(card))
        .with_priority(2)
        .into_any_element()
}

/// Wrapped ancestor trail displayed inside a popover without ellipsis truncation.
pub struct AnnotationPathProps {
    pub id: ElementId,
    pub labels: Vec<SharedString>,
    pub width: f32,
    pub interactive: bool,
}

/// Render a wrapping ancestor path inside an annotation popover.
///
/// When `props.interactive` is `true`, clicking crumb `ix` invokes `on_click_crumb(ix, ...)`.
pub fn annotation_path(
    props: AnnotationPathProps,
    cx: &App,
    on_click_crumb: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let on_click = Rc::new(on_click_crumb);
    let mut path = div()
        .id(props.id)
        .mx(px(TEXT_INSET * 0.5))
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_start()
        .text_size(theme.font_size.caption)
        .line_height(px(f32::from(theme.font_size.caption) + 7.))
        .text_color(theme.colors.muted);
    for (ix, label) in props.labels.into_iter().enumerate() {
        let on_crumb = on_click.clone();
        let crumb = div()
            .id(("annotation-ancestor", ix))
            .flex_none()
            .max_w(px(props.width))
            .min_w_0()
            .flex()
            .items_start()
            .px(px(TEXT_INSET * 0.5))
            .rounded(theme.radius.sm)
            .when(ix > 0, |el| el.child(div().flex_none().pr(px(4.)).text_color(theme.colors.faint).child("/")))
            .child(div().min_w_0().whitespace_normal().child(label))
            .when(props.interactive, |el| {
                el.cursor_pointer()
                    .hover(|s| s.bg(theme.colors.hover).text_color(theme.colors.link))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_crumb(ix, window, cx);
                    })
            });
        path = path.child(crumb);
    }
    path.into_any_element()
}

/// Header line for a references popover showing the backlink count.
pub fn annotation_references_header(count: usize) -> AnyElement {
    annotation_line().font_weight(FontWeight::SEMIBOLD).child(t!("outline.link_count", count = count)).into_any_element()
}

/// Single-line import-source badge body inside an annotation popover.
pub fn annotation_import_badge(label: impl Into<SharedString>, cx: &App) -> AnyElement {
    annotation_line().text_color(cx.theme().colors.text).child(label.into()).into_any_element()
}

/// Single item in a path-level popover list.
#[derive(Clone, Debug)]
pub struct AnnotationPathItem {
    pub id: ElementId,
    pub label: SharedString,
}

/// Render a vertical list of selectable path levels inside an annotation popover.
pub fn annotation_path_list(
    items: Vec<AnnotationPathItem>,
    cx: &App,
    on_click: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let count = items.len();
    let emit = Rc::new(on_click);
    items
        .into_iter()
        .enumerate()
        .map(|(ix, item)| {
            let on_pick = emit.clone();
            HoverRow::new(item.id)
                .w_full()
                .min_w_0()
                .hover_text_color(theme.colors.link)
                .child(annotation_line().when(ix + 1 == count, |d| d.font_weight(FontWeight::MEDIUM)).child(item.label))
                .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| on_pick(ix, window, cx))
                .into_any_element()
        })
        .collect()
}

/// View model for an internal-link hover preview card.
pub struct AnnotationLinkPreview {
    pub id: ElementId,
    pub path: AnyElement,
    pub mirror: bool,
    pub text: SharedString,
    pub note: SharedString,
    pub children: Vec<SharedString>,
    pub more_children: usize,
    pub interactive: bool,
}

/// Fallback body shown when an internal link's target has been deleted.
pub fn annotation_link_deleted(cx: &App) -> Vec<AnyElement> {
    vec![annotation_line().text_color(cx.theme().colors.muted).child(t!("toast.bullet_deleted")).into_any_element()]
}

/// Render an internal-link preview body (ancestor path, mirror badge, title, note, child branch).
pub fn annotation_link_preview(
    preview: AnnotationLinkPreview,
    cx: &App,
    on_open: impl Fn(&mut Window, &mut App) + 'static,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let mut content = vec![preview.path];
    if preview.mirror {
        content.push(
            annotation_line().text_size(theme.font_size.caption).text_color(theme.colors.link).child(t!("slash.mirror")).into_any_element(),
        );
    }
    content.push(annotation_line().font_family(theme.fonts.content).font_weight(FontWeight::MEDIUM).child(preview.text).into_any_element());
    if !preview.note.is_empty() {
        content
            .push(annotation_line().font_family(theme.fonts.content).text_color(theme.colors.muted).child(preview.note).into_any_element());
    }
    if !preview.children.is_empty() {
        let mut branch = div()
            .ml(px(TEXT_INSET))
            .mr(px(TEXT_INSET))
            .mt(px(4.))
            .pl(px(10.))
            .border_l_1()
            .border_color(theme.colors.guide)
            .text_color(theme.colors.muted)
            .text_size(theme.font_size.caption);
        for k in preview.children {
            branch = branch.child(div().w_full().min_w_0().whitespace_normal().child(k));
        }
        if preview.more_children > 0 {
            branch = branch.child(format!("+{}", preview.more_children));
        }
        content.push(branch.into_any_element());
    }
    if preview.interactive {
        vec![HoverRow::new(preview.id)
            .w_full()
            .min_w_0()
            .py_1()
            .children(content)
            .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| on_open(window, cx))
            .into_any_element()]
    } else {
        vec![div().id(preview.id).py_1().children(content).into_any_element()]
    }
}

/// View model for math parser error / tolerant recovery diagnostics inside an annotation popover.
#[derive(Clone, Debug)]
pub struct MathErrorView {
    pub source: SharedString,
    pub diagnostics: Arc<[RepairDiagnostic]>,
    pub hard_error: Option<SharedString>,
}

/// Render the diagnostic list and optional full LaTeX source for a math error popover.
pub fn annotation_math_error_body(view: &MathErrorView, cx: &App) -> Vec<AnyElement> {
    let theme = cx.theme();
    let tone = if view.hard_error.is_some() { theme.colors.danger } else { theme.colors.orange };
    let title = if view.hard_error.is_some() {
        t!("outline.math_error_title").to_string()
    } else {
        t!("outline.math_warning_title", count = view.diagnostics.len())
    };
    let mut out = vec![annotation_line()
        .flex()
        .items_start()
        .gap_1()
        .child(icon("triangle-alert", 13. * theme.ui_scale, tone).flex_none())
        .child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(title))
        .into_any_element()];
    let mut show_source = view.hard_error.is_some();
    if let Some(err) = &view.hard_error {
        out.push(annotation_line().text_color(theme.colors.text).child(err.clone()).into_any_element());
    } else {
        for diag in view.diagnostics.iter() {
            let (line_num, col, before, highlighted, after) = format_diagnostic_excerpt(&view.source, &diag.span);
            let loc = format!("{} · {}", diag.code.code(), t!("outline.math_pos", line = line_num, col = col));
            let msg = format!("ParseError: {}", diag.message);
            show_source |= before.starts_with('…') || after.ends_with('…') || highlighted.ends_with('…');
            // One text layout keeps wrapping and UTF-8 byte ranges in
            // agreement, even when the highlighted token crosses a line.
            let runs: Vec<_> = [(&before, false), (&highlighted, true), (&after, false)]
                .into_iter()
                .filter(|(text, _)| !text.is_empty())
                .map(|(text, hit)| TextRun {
                    len: text.len(),
                    font: gpui::font(theme.fonts.mono),
                    color: if hit { theme.colors.text } else { theme.colors.muted },
                    background_color: hit.then(|| tone.opacity(0.18)),
                    underline: None,
                    strikethrough: None,
                })
                .collect();
            let snippet = StyledText::new(format!("{before}{highlighted}{after}")).with_runs(runs);
            out.push(
                annotation_line()
                    .child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(loc))
                    .child(div().font_weight(FontWeight::MEDIUM).child(recovery_code_label(diag.code)))
                    .child(div().child(msg))
                    .child(div().mt(px(3.)).font_family(theme.fonts.mono).text_size(theme.font_size.caption).child(snippet))
                    .into_any_element(),
            );
        }
    }
    // Keep a single complete, scrollable copy when the diagnostic is
    // only an excerpt. Hard errors used to discard everything past 120.
    if show_source && !view.source.is_empty() {
        out.push(
            annotation_line()
                .font_family(theme.fonts.mono)
                .text_size(theme.font_size.caption)
                .text_color(theme.colors.muted)
                .child(view.source.clone())
                .into_any_element(),
        );
    }
    out
}

/// The size [`math_warning_badge`] takes, for a layout that keeps room for it.
pub fn math_warning_badge_size(theme: &crate::ui::theme::Theme) -> gpui::Size<Pixels> {
    let icon = 12. * theme.ui_scale;
    gpui::size(px(icon + 6.), px(icon + 4.))
}

/// Compact warning/error triangle badge placed next to malformed math formulas.
///
/// Returns `None` when there are no diagnostics and no hard error. When
/// `interactive` is `true`, the returned element is styled with pointer hover
/// feedback so callers can attach a popover anchor or click handler.
pub fn math_warning_badge(
    id_key: impl Into<ElementId>,
    diagnostics_empty: bool,
    has_hard_error: bool,
    interactive: bool,
    cx: &App,
) -> Option<Stateful<Div>> {
    if diagnostics_empty && !has_hard_error {
        return None;
    }
    let theme = cx.theme();
    let tone = if has_hard_error { theme.colors.danger } else { theme.colors.orange };
    let btn =
        div().id(id_key).flex_none().flex().items_center().justify_center().px(px(3.)).py(px(2.)).rounded(theme.radius.sm).child(icon(
            "triangle-alert",
            12.0 * theme.ui_scale,
            tone,
        ));
    Some(if interactive { btn.cursor_pointer().hover(move |s| s.bg(tone.opacity(0.14))) } else { btn })
}

pub fn recovery_code_label(code: RecoveryCode) -> &'static str {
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
pub fn format_diagnostic_excerpt(source: &str, span: &Range<usize>) -> (usize, usize, String, String, String) {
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
    fn annotation_paths_fit_the_scroll_body_instead_of_a_desktop_width() {
        for w in [320., 390., 640., 1280.] {
            for scale in [1., 18. / 13.] {
                let view = gpui::size(px(w), px(640.));
                for x in [0., w * 0.5, w] {
                    let frame = AnnotationFrame::measure(view, point(px(x), px(230.)), scale);
                    assert!(frame.position.x >= px(ANNOTATION_EDGE));
                    assert!(frame.position.x + frame.width <= view.width - px(ANNOTATION_EDGE));
                    assert_eq!(frame.body, f32::from(frame.width - (frame.inset + px(1.)) * 2.));
                    assert_eq!(frame.path_width() + TEXT_INSET, frame.body);
                    assert!(frame.path_width() >= 260.);
                }
            }
        }
    }

    #[test]
    fn annotation_scroll_limit_excludes_the_anchor_and_chrome_on_short_screens() {
        for h in [240., 320., 640., 844.] {
            for y in [0., h * 0.5, h - 8.] {
                let view = gpui::size(px(320.), px(h));
                let frame = AnnotationFrame::measure(view, point(px(300.), px(y)), 18. / 13.);
                let outer = frame.max_height + (frame.inset + px(1.)) * 2.;
                assert!(frame.max_height >= frame.line * 2.);
                match frame.anchor {
                    Anchor::TopLeft => {
                        assert!(frame.position.y > px(y));
                        assert!(frame.position.y + outer <= view.height - px(ANNOTATION_EDGE));
                    }
                    Anchor::BottomLeft => {
                        assert!(frame.position.y < px(y));
                        assert!(frame.position.y - outer >= px(ANNOTATION_EDGE));
                    }
                    _ => panic!("annotation should dock above or below"),
                }
            }
        }
    }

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
