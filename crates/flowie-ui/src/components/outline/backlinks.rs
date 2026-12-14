//! Display-only backlinks and mirrors chrome: [`ReferenceGrid`] layout,
//! snippet highlighting, group wrappers, and collapsible [`outline_backlink_row`]
//! for both page footer and popover surfaces.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, Div, MouseButton, Stateful, StyledText, TextRun, Window};
use scrollmap::wrap_lines;

use super::{bullet_dot, bullet_row_with, indent_guides, note_metrics, outline_marker_width, OutlineGrid, OUTLINE_MARKER_GAP, PAD_X};
use crate::config::LineSpacing;
use crate::text::display::{render_rich_pieces, same_internal_link_id, MathDisplayLayout, RichDisplayOptions, RichMathPiece};
use crate::text::editor::PilledText;
use crate::text::rich::{self, Click, Piece};
use crate::ui::icons::icon;
use crate::ui::styled::v_flex;
use crate::ui::theme::{ContentMetrics, Theme, DEFAULT_CONTENT_SIZE};

pub const FOOTER_MAX_LINES: usize = 4;
pub const MAX_BACKLINK_DEPTH: usize = 16;

/// Reuse the page's indentation and guide positions, but do not consume
/// the last six note characters on a phone. The visible rail can stop
/// moving without limiting navigation into the actual source tree.
#[derive(Clone, Copy, PartialEq)]
pub struct ReferenceGrid {
    pub outline: OutlineGrid,
    pub level: u16,
    pub marker: f32,
    pub text_width: f32,
    pub room_for_guide: bool,
}

impl ReferenceGrid {
    pub fn at(column: f32, content: &ContentMetrics, depth: usize) -> Self {
        let outline = OutlineGrid::new(column, content);
        let marker = outline_marker_width(content);
        let budget = column - PAD_X - marker - OUTLINE_MARKER_GAP;
        let pitch = outline.left(1) - outline.left(0);
        let last = ((budget - outline.left(0) - 6. * content.note.size) / pitch).floor().max(0.) as u16;
        let level = (depth as u16).min(last);
        let text_width = (budget - outline.left(level)).max(0.);
        Self { outline, level, marker, text_width, room_for_guide: level < last }
    }
}

pub fn can_disclose(has_children: bool, depth: usize, on_path: bool) -> bool {
    has_children && depth < MAX_BACKLINK_DEPTH && !on_path
}

/// Estimates wrapped visual line count for a backlink body snippet.
pub fn estimate_wrapped_lines(display_text: &str, avail_width: f32, font_size: f32, font: &gpui::Font, window: &Window) -> usize {
    if display_text.is_empty() {
        return 1;
    }
    let system = window.text_system();
    let font_id = system.resolve_font(font);
    let mut glyphs: HashMap<char, f32> = HashMap::new();
    wrap_lines(display_text, avail_width, |ch| {
        *glyphs.entry(ch).or_insert_with(|| system.advance(font_id, px(font_size), ch).map_or(font_size * 0.5, |a| f32::from(a.width)))
    })
}

/// Projection for rendering a rich-text + inline/display math footer backlink body
/// with target link-pill highlighting and [`FOOTER_MAX_LINES`] clamping.
pub struct FooterBacklinkBodyProps<'a> {
    pub raw: &'a str,
    pub code: bool,
    pub completed: bool,
    pub highlights: &'a [String],
    pub target_link_id: Option<&'a str>,
    pub avail_width: f32,
    pub font_size: f32,
    pub line_h: f32,
    pub text_expanded: bool,
    pub untitled_label: &'static str,
}

/// Builds a plain measurement string across text/math pieces and tints internal
/// link pills targeting `target_link_id` (unless already highlighted as a search hit).
pub fn measure_and_highlight_link_pills(pieces: &mut [Piece], target_link_id: Option<&str>, theme: &Theme) -> String {
    let mut plain_measure = String::new();
    for piece in pieces {
        match piece {
            Piece::Text { text, clicks, pills, .. } => {
                plain_measure.push_str(text);
                if let Some(want) = target_link_id {
                    for (click_range, click) in clicks.iter() {
                        if matches!(click, Click::Node(id) if same_internal_link_id(id, want)) {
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
    plain_measure
}

/// Renders a rich-text + inline/display math backlink body for the page footer,
/// returning `(body_element, overflows)` where `overflows` indicates whether the
/// estimated wrapped line count exceeds [`FOOTER_MAX_LINES`].
pub fn render_footer_backlink_body(
    props: FooterBacklinkBodyProps<'_>,
    theme: Theme,
    window: &Window,
    render_math_badge: impl FnMut(&RichMathPiece) -> Option<AnyElement>,
) -> (AnyElement, bool) {
    if props.raw.trim().is_empty() {
        return (div().w_full().min_w_0().text_color(theme.colors.muted).child(props.untitled_label).into_any_element(), false);
    }
    let mut font = window.text_style().font();
    font.family = theme.fonts.content.into();
    let color = if props.completed { theme.colors.muted } else { theme.colors.text };
    let style = rich::Style {
        theme: &theme,
        font: font.clone(),
        color,
        completed: props.completed,
        highlights: props.highlights,
        code: props.code,
        overdue_before: None,
    };
    let (mut pieces, _) = rich::build_display(props.raw, &style);
    let plain_measure = measure_and_highlight_link_pills(&mut pieces, props.target_link_id, &theme);

    let overflows = estimate_wrapped_lines(&plain_measure, props.avail_width, props.font_size, &font, window) > FOOTER_MAX_LINES;
    let has_math = pieces.iter().any(|p| matches!(p, Piece::Math { .. }));
    let has_pills = pieces.iter().any(|p| matches!(p, Piece::Text { pills, .. } if !pills.is_empty()));
    let body = if !has_math && !has_pills {
        match pieces.into_iter().next() {
            Some(Piece::Text { text, runs, pills, .. }) => {
                div().w_full().min_w_0().child(PilledText::new(text, runs, pills, theme.radius.sm))
            }
            _ => div().w_full().min_w_0().text_color(theme.colors.muted).child(props.untitled_label),
        }
    } else {
        let inline_children = render_rich_pieces(
            pieces,
            &RichDisplayOptions {
                font: &font,
                font_size: props.font_size,
                line_h: props.line_h,
                color,
                pill_radius: theme.radius.sm,
                math_layout: MathDisplayLayout::Compact,
            },
            window,
            render_math_badge,
        );
        div().w_full().min_w_0().flex().flex_wrap().items_end().children(inline_children)
    };

    let clamped =
        if overflows && !props.text_expanded { body.max_h(px(FOOTER_MAX_LINES as f32 * props.line_h)).overflow_hidden() } else { body };
    (clamped.into_any_element(), overflows)
}

/// Plain text snippet with an optional highlighted match range (e.g., for popover backlinks).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BacklinkSnippet {
    pub text: String,
    pub highlight: Option<Range<usize>>,
}

/// Renders a link-centered backlink snippet with optional link highlight tint.
pub fn render_backlink_snippet(snippet: BacklinkSnippet, untitled_label: &'static str, theme: Theme, window: &Window) -> AnyElement {
    let font = window.text_style().font();
    if snippet.text.is_empty() {
        return div().flex_1().min_w_0().text_color(theme.colors.muted).child(untitled_label).into_any_element();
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
                background_color: Some(theme.colors.link_bg),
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

/// Wraps a parent breadcrumb path aligned with the footer's reading margin.
pub fn outline_backlink_footer_header(inset: f32, path: AnyElement) -> AnyElement {
    div().pl(px(inset - 4.)).pr(px(PAD_X)).child(path).into_any_element()
}

/// Wraps a parent path header and its grouped backlink rows.
pub fn outline_backlink_group(header: AnyElement, rows: Vec<AnyElement>) -> AnyElement {
    div().flex().flex_col().gap(px(2.)).pt_2().pb_1().child(header).children(rows).into_any_element()
}

/// Typed interaction intent emitted by [`outline_backlink_row`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BacklinkRowIntent {
    ToggleExpand,
    ZoomTo,
    Locate,
    ToggleTextExpand,
}

/// Projection for a single backlink or mirror row in the page footer or popover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BacklinkRowProps {
    pub id_salt: usize,
    pub depth: usize,
    pub content_width: f32,
    pub in_popover: bool,
    pub can_expand: bool,
    pub is_expanded: bool,
    pub folded_kids: bool,
    pub is_mirror: bool,
    pub completed: bool,
    pub overflows: bool,
    pub is_text_expanded: bool,
    pub spacing: LineSpacing,
    pub expand_label: &'static str,
    pub collapse_label: &'static str,
    pub show_more_label: &'static str,
    pub show_less_label: &'static str,
}

/// Renders a backlink/mirror row with disclosure chevron, bullet marker, body,
/// optional Show more/less toggle, and nested child rows.
pub fn outline_backlink_row(
    theme: Theme,
    props: BacklinkRowProps,
    body: AnyElement,
    children: Vec<AnyElement>,
    on_intent: impl Fn(&BacklinkRowIntent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    outline_backlink_row_with_text_decorator(theme, props, body, children, on_intent, |el| el)
}

/// Same as [`outline_backlink_row`], allowing hosts to wrap the clickable text
/// container (e.g., to attach hover link popovers).
pub fn outline_backlink_row_with_text_decorator(
    theme: Theme,
    props: BacklinkRowProps,
    body: AnyElement,
    children: Vec<AnyElement>,
    on_intent: impl Fn(&BacklinkRowIntent, &mut Window, &mut App) + 'static,
    decorate_text: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> AnyElement {
    let on_intent: Rc<dyn Fn(&BacklinkRowIntent, &mut Window, &mut App)> = Rc::new(on_intent);
    let grid = ReferenceGrid::at(props.content_width, &theme.content, props.depth);
    let content = if props.in_popover { ContentMetrics::from_base(DEFAULT_CONTENT_SIZE) } else { theme.content };
    let (size, line_h) =
        if props.in_popover { (content.note.size, content.note.line_height) } else { note_metrics(props.spacing, &content) };
    let marker = if props.in_popover { outline_marker_width(&content) } else { grid.marker };
    let glyph = if props.in_popover { 11. } else { content.len(15.).min(18.) };

    let chevron_key = if props.in_popover { "popover-ref-chevron" } else { "backlink-chevron" };
    let dot_key = if props.in_popover { "popover-ref-dot" } else { "backlink-dot" };
    let row_key = if props.in_popover { "popover-ref" } else { "backlink" };
    let text_key = if props.in_popover { "popover-ref-text" } else { "backlink-text" };

    let chevron = if props.can_expand {
        let on_toggle = Rc::clone(&on_intent);
        div()
            .id((chevron_key, props.id_salt))
            .role(gpui::Role::Button)
            .aria_expanded(props.is_expanded)
            .aria_label(if props.is_expanded { props.collapse_label } else { props.expand_label })
            .flex_none()
            .w(px(if props.in_popover { 16. } else { 18. }))
            .h(px(line_h))
            .when(!props.in_popover, |el| el.absolute().left(px(grid.outline.left(grid.level) - PAD_X)).top(px(3.)))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .cursor_pointer()
            .hover(|s| s.bg(theme.colors.hover))
            .child(icon(if props.is_expanded { "chevron-down" } else { "chevron-right" }, glyph, theme.colors.muted))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                on_toggle(&BacklinkRowIntent::ToggleExpand, window, cx);
            })
            .into_any_element()
    } else {
        // Only the compact popover keeps the disclosure in the flex row.
        div().flex_none().w(px(16.)).h(px(line_h)).into_any_element()
    };

    let on_zoom = Rc::clone(&on_intent);
    let dot = div()
        .id((dot_key, props.id_salt))
        .flex_none()
        .w(px(marker))
        .h(px(line_h))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .child(bullet_dot(theme, &content, props.folded_kids, props.is_mirror, props.completed))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            on_zoom(&BacklinkRowIntent::ZoomTo, window, cx);
        });

    let on_locate = Rc::clone(&on_intent);
    let text_btn = decorate_text(
        div()
            .id((text_key, props.id_salt))
            .w_full()
            .min_w_0()
            .cursor_pointer()
            .child(body)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| on_locate(&BacklinkRowIntent::Locate, window, cx)),
    );

    let mut text_col = v_flex().flex_1().min_w_0().items_start().child(text_btn);
    if !props.in_popover && props.overflows {
        let on_more = on_intent;
        let label = if props.is_text_expanded { props.show_less_label } else { props.show_more_label };
        text_col = text_col.child(
            div()
                .id(("backlink-more", props.id_salt))
                .mt(px(2.))
                .px_1()
                .rounded_sm()
                .text_size(theme.font_size.caption)
                .line_height(theme.control.medium)
                .text_color(theme.colors.link)
                .cursor_pointer()
                .hover(|s| s.bg(theme.colors.hover))
                .child(label)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_more(&BacklinkRowIntent::ToggleTextExpand, window, cx);
                }),
        );
    }

    let row = div()
        .id((row_key, props.id_salt))
        .relative()
        .w_full()
        .rounded(theme.radius.sm)
        .text_size(px(size))
        .line_height(px(line_h))
        .hover(|s| s.bg(theme.colors.hover));
    let row = if props.in_popover {
        row.flex().items_start().gap(px(4.)).px(px(4.)).py(px(3.)).rounded(theme.radius.sm).child(chevron).child(dot).child(text_col)
    } else {
        let center = 3. + line_h * 0.5;
        let gap = props.can_expand.then_some((center - glyph * 0.5, center + glyph * 0.5));
        let branch = (props.is_expanded && grid.room_for_guide).then_some(center + content.len(10.));
        row.children(indent_guides(grid.level, grid.outline, theme, gap, branch, None)).child(
            bullet_row_with(grid.outline.left(grid.level), 3., 3.)
                .when(props.can_expand, |body| body.child(chevron))
                .child(dot)
                .child(text_col.pl(px(OUTLINE_MARKER_GAP)).font_family(theme.fonts.content)),
        )
    };

    if children.is_empty() {
        return row.into_any_element();
    }
    if !props.in_popover {
        // Rows use absolute page coordinates, not nested padding or borders.
        return v_flex().w_full().child(row).children(children).into_any_element();
    }

    div()
        .flex()
        .flex_col()
        .w_full()
        .child(row)
        .child(
            div().ml(px(32.5)).pl(px(3.5)).border_l_1().border_color(theme.colors.guide).flex().flex_col().gap(px(1.)).children(children),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::outline::title_inset;
    use crate::ui::theme::CONTENT_SIZES;

    #[test]
    fn references_follow_the_paper_grid_without_losing_the_reading_column() {
        for column in [320., 390., 960.] {
            for size in CONTENT_SIZES {
                let content = ContentMetrics::from_base(f32::from(size));
                let level_zero = ReferenceGrid::at(column, &content, 0);
                assert_eq!(column - PAD_X - level_zero.text_width, title_inset(column, &content));
                for depth in 0..=MAX_BACKLINK_DEPTH {
                    let row = ReferenceGrid::at(column, &content, depth);
                    assert_eq!(row.outline.left(row.level) + row.marker + OUTLINE_MARKER_GAP + row.text_width + PAD_X, column);
                    assert!(row.text_width >= content.note.size * 6.);
                    let next = ReferenceGrid::at(column, &content, depth + 1);
                    assert_eq!(row.room_for_guide, next.level > row.level);
                }
            }
        }
    }

    #[test]
    fn reference_disclosure_stops_at_the_recursion_boundary_or_a_mirror_cycle() {
        assert!(can_disclose(true, MAX_BACKLINK_DEPTH - 1, false));
        assert!(!can_disclose(true, MAX_BACKLINK_DEPTH, false));
        assert!(!can_disclose(true, 1, true));
        assert!(!can_disclose(false, 1, false));
    }

    #[test]
    fn footer_backlink_measure_highlights_target_link_pills_and_keeps_search_hits() {
        const TARGET_ID: &str = "c239e043175d4aa28788a118eaf4eb92";
        const OTHER_ID: &str = "a239e043175d4aa28788a118eaf4eb99";
        let theme = Theme::light();
        let raw = format!("See [Target](flowie:{TARGET_ID}) and [Other](flowie:{OTHER_ID}) with $x^2$ and $$y$$");
        let style = rich::Style {
            theme: &theme,
            font: gpui::font(theme.fonts.content),
            color: theme.colors.text,
            completed: false,
            highlights: &[],
            code: false,
            overdue_before: None,
        };
        let (mut pieces, _) = rich::build_display(&raw, &style);
        let measured = measure_and_highlight_link_pills(&mut pieces, Some("C239E043-175D-4AA2-8788-A118EAF4EB92"), &theme);
        assert!(measured.contains("See Target and Other with $x^2$ and \ny\n"), "measured={measured:?}");
        let Some(Piece::Text { pills, .. }) = pieces.first() else { panic!("expected leading text piece") };
        assert_eq!(pills.len(), 2);
        assert_eq!(pills[0].bg, theme.colors.link.opacity(0.18));
        assert_eq!(pills[1].bg, theme.colors.link_bg);

        // Search hit on the target link pill preserves search_hit background.
        let hit = vec!["target".to_string()];
        let hit_style = rich::Style { highlights: &hit, font: gpui::font(theme.fonts.content), ..style };
        let (mut hit_pieces, _) = rich::build_display(&raw, &hit_style);
        measure_and_highlight_link_pills(&mut hit_pieces, Some(TARGET_ID), &theme);
        let Some(Piece::Text { pills: hit_pills, .. }) = hit_pieces.first() else { panic!("expected leading text piece") };
        assert_eq!(hit_pills[0].bg, theme.colors.search_hit);
    }
}
