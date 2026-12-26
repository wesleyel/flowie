//! Outline row, marker, guide, and inline editor presentation (`flowie-ui`).
//!
//! Layout geometry, light/dark row states, markers, indent guides, and editor
//! surface painting live here; `flowie-app` owns tree data, queries, IME input
//! handling, shortcuts, undo/redo, and persistence.

pub mod backlinks;
pub mod capsule;
pub mod footer;
pub mod header;
pub mod inline;
pub mod math_bar;
pub mod popover;
pub mod rows;
pub mod selection_toolbar;

pub use footer::{MarkLayout, SummaryCount};
pub use rows::{
    outline_drop_indicator, outline_ghost_row, outline_query_pagination, outline_query_source_margin, DragPreview, QueryPaginationIntent,
    QueryPaginationProps, QuerySourceProps, QuerySourceTip,
};

use std::ops::Range;

use gpui::{
    canvas, div, fill, point, prelude::*, px, radians, svg, AnyElement, App, Bounds, Div, ElementId, FocusHandle, FontWeight, Hsla,
    IntoElement, Pixels, Rgba, SharedString, Stateful, TextLayout, Transformation, Window,
};

use crate::components::Checkbox;
use crate::config::{LineSpacing, MathAlign};
use crate::text::editor::paint_selection;
use crate::ui::anim::MotionFrame;
use crate::ui::icons::{icon, path as icon_path, SM};
use crate::ui::theme::{ContentMetrics, Theme};

pub const PAD_X: f32 = 20.0;
pub const INDENT: f32 = 24.0;
pub const OUTLINE_MARKER_GAP: f32 = 6.0;

pub fn outline_marker_width(content: &ContentMetrics) -> f32 {
    content.len(18.)
}

/// The page title hangs from the same margin as the first line of body
/// text. In a split pane narrower than five title em, give the gutter back.
pub fn title_inset(column: f32, content: &ContentMetrics) -> f32 {
    let hanging = PAD_X + outline_marker_width(content) + OUTLINE_MARKER_GAP;
    if column - hanging - PAD_X >= 5. * content.title.size {
        hanging
    } else {
        PAD_X
    }
}

/// A single grid for the visible hierarchy, its guides and drag targets.
/// A default-font phone or a wider page retains the original 24 px pitch.
/// In a tight column, leave roughly six em for an ISO date six levels in.
/// Never squeeze a level below the 18 px disclosure hit area.
#[derive(Clone, Copy, PartialEq)]
pub struct OutlineGrid {
    pitch: f32,
    pub last_slot: u16,
}

impl OutlineGrid {
    pub fn new(column: f32, content: &ContentMetrics) -> Self {
        let available = column - 2. * PAD_X - outline_marker_width(content) - OUTLINE_MARKER_GAP;
        let pitch = ((available - 6. * content.body.size) / 6.).round().clamp(18., INDENT);
        // Keep the original depth grid, but stop spending body space on
        // more indentation once only an ISO date would fit.
        let last_slot = ((available - content.len(85.)) / pitch).floor().max(0.) as u16;
        Self { pitch, last_slot }
    }

    pub fn left(self, depth: u16) -> f32 {
        PAD_X + f32::from(depth) * self.pitch
    }

    pub fn row_left(self, depth: u16) -> f32 {
        self.left(depth.min(self.last_slot))
    }

    pub fn drop_depth(self, x: f32) -> u16 {
        ((x - PAD_X) / self.pitch).floor().max(0.) as u16
    }

    /// Both halves of a gap use the live row above it as their origin.
    /// Keep full slots for its parent, sibling and child destinations;
    /// distribute only more distant ancestors across the remaining gutter.
    pub fn drop_depth_after(self, above: u16, x: f32) -> u16 {
        if x < PAD_X {
            return 0;
        }
        let slot = self.drop_depth(x);
        let hidden = above.saturating_sub(self.last_slot);
        if hidden == 0 || slot >= self.last_slot.saturating_sub(1) {
            return hidden.saturating_add(slot);
        }
        // At least two slots fit here. Quantize to real gutter pixels so
        // each addressable destination has one stable insertion line.
        let span = self.left(self.last_slot - 1) - PAD_X;
        (f64::from((x - PAD_X).floor()) * f64::from(above - 1) / f64::from(span)).floor() as u16
    }

    /// Start of the pointer band for the actual, possibly clamped destination.
    pub fn drop_left_after(self, above: u16, depth: u16) -> f32 {
        let hidden = above.saturating_sub(self.last_slot);
        if hidden > 0 && self.last_slot < 2 && depth == 0 {
            // In a tiny split, only the outer margin still selects the root.
            return 0.;
        }
        if hidden == 0 || depth >= above.saturating_sub(1) {
            return self.left(depth.saturating_sub(hidden));
        }
        let span = self.left(self.last_slot.saturating_sub(1)) - PAD_X;
        PAD_X + (f64::from(depth) * f64::from(span) / f64::from(above - 1)).ceil() as f32
    }
}

/// Font size and line height of a row's note.
pub fn note_metrics(spacing: LineSpacing, content: &ContentMetrics) -> (f32, f32) {
    (content.note.size, spacing.scale_line_h(content.note.line_height))
}

pub fn bullet_row_with(left: f32, top_pad: f32, bottom_pad: f32) -> Div {
    div().relative().flex().items_start().pl(px(left)).pr(px(PAD_X)).pt(px(top_pad)).pb(px(bottom_pad))
}

/// The hit target stays in the gutter, with a 2px gap before the marker.
/// Only the glyph scales: moving the target can steal clicks from a checkbox.
pub fn fold_chevron_geometry(marker_left: f32, content: &ContentMetrics) -> (f32, f32, f32) {
    let hit_width = 18.;
    (marker_left - hit_width - 2., hit_width, content.len(15.).min(hit_width))
}

pub fn disclosure_gap(top: f32, line_height: f32, width: f32) -> (f32, f32) {
    let glyph = width.min(line_height);
    let center = top + line_height * 0.5;
    (center - glyph * 0.5, center + glyph * 0.5)
}

/// Geometry `(left, top, side)` for a secondary mirror ring placed inside the
/// marker gap, kept below the upper-right unread pip.
pub fn mirror_annotation_geometry(marker_width: f32, line_h: f32) -> (f32, f32, f32) {
    let side = 4.;
    (marker_width + (OUTLINE_MARKER_GAP - side) * 0.5, (line_h * 0.5).round(), side)
}

/// Each ancestor owns a continuous spine through wrapped text, notes and
/// pictures. Only split the immediate parent's line behind a disclosure.
/// A branch may lead into a visible child; start its spine under the marker
/// so that it joins the child's guide at the same pixel.
pub fn indent_guides(
    depth: u16,
    grid: OutlineGrid,
    theme: Theme,
    disclosure: Option<(f32, f32)>,
    branch_start: Option<f32>,
    active: Option<u16>,
) -> impl Iterator<Item = Div> {
    guide_segments(depth, grid, theme, disclosure, branch_start, active, false)
}

fn guide_segments(
    depth: u16,
    grid: OutlineGrid,
    theme: Theme,
    disclosure: Option<(f32, f32)>,
    branch_start: Option<f32>,
    active: Option<u16>,
    hover_only: bool,
) -> impl Iterator<Item = Div> {
    // Keep only the nearest guides. Once two adjacent depths share the
    // last slot, a new spine below that marker would run into its child.
    let hidden = depth.saturating_sub(grid.last_slot);
    let active = active.and_then(|level| level.checked_sub(hidden));
    let branch_start = branch_start.filter(|_| depth < grid.last_slot);
    let depth = depth.min(grid.last_slot);
    let center = (outline_marker_width(&theme.content) - 1.) / 2.;
    let guide = move |level: u16| {
        let ink = if active == Some(level) { theme.colors.accent.opacity(0.5) } else { theme.colors.guide };
        div().absolute().left(px(grid.left(level) + center)).w(px(1.)).bg(ink)
    };
    let gap = disclosure.filter(|_| depth > 0);
    // Backlinks have permanent controls. Only outline rows fill the gap at rest.
    let bridge = gap
        .filter(|_| hover_only)
        .map(|(start, end)| guide(depth - 1).top(px(start)).h(px(end - start)).group_hover("row", |s| s.opacity(0.)));
    let tail = gap.map(|(_, end)| guide(depth - 1).top(px(end)).bottom_0());
    (0..depth)
        .map(move |level| {
            let line = guide(level).top_0();
            match gap {
                Some((start, _)) if level + 1 == depth => line.h(px(start)),
                _ => line.bottom_0(),
            }
        })
        .chain(bridge)
        .chain(tail)
        .chain(branch_start.map(|start| guide(depth).top(px(start)).bottom_0()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlineDotStyle {
    pub size: f32,
    pub primary_ink: bool,
    pub folded: bool,
    pub mirror: bool,
    pub completed: bool,
    pub active: bool,
    pub hover_only: bool,
}

impl Default for OutlineDotStyle {
    fn default() -> Self {
        Self { size: 6., primary_ink: false, folded: false, mirror: false, completed: false, active: false, hover_only: false }
    }
}

pub fn bullet_dot(theme: Theme, content: &ContentMetrics, folded: bool, mirror: bool, completed: bool) -> Div {
    outline_dot(theme, content, OutlineDotStyle { folded, mirror, completed, ..Default::default() })
}

/// Scaled dot marker centered in a fixed 17px hover halo container so changing
/// dot weight never alters its hit area, hover halo, or grid position.
pub fn outline_dot(theme: Theme, content: &ContentMetrics, style: OutlineDotStyle) -> Div {
    let size = if style.mirror {
        8.
    } else if style.active && style.size < 7. {
        7.
    } else {
        style.size
    };
    let marker = div().rounded_full().size(px(content.len(size)));
    let marker = if style.mirror {
        marker.border_1().border_color(if style.completed { theme.colors.muted } else { theme.colors.accent })
    } else {
        marker.bg(if style.active {
            theme.colors.accent
        } else if style.completed {
            theme.colors.faint
        } else if style.primary_ink {
            theme.colors.text
        } else {
            theme.colors.bullet
        })
    };
    div()
        .size(px(content.len(17.)))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(style.folded, |dot| dot.bg(theme.colors.row_selected))
        .hover(|s| s.bg(theme.colors.bullet_ring))
        .when(style.hover_only, |dot| dot.opacity(0.).group_hover("row", |s| s.opacity(1.)))
        .child(marker)
}

/// Unified Paper light & dark row wash tokens.
/// Selection and open context-menu targets are frameless (`row_selected`),
/// editing uses a column-width light tint with no stroke, and hover sits softer beneath them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlineRowSurface {
    pub selected_bg: Hsla,
    pub menu_target_bg: Hsla,
    pub editing_bg: Hsla,
    pub hover_bg: Hsla,
    pub flash_bg: Hsla,
    pub corner_radius: Pixels,
}

impl OutlineRowSurface {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            selected_bg: theme.colors.row_selected,
            menu_target_bg: theme.colors.row_selected,
            editing_bg: theme.colors.editing_bg,
            hover_bg: theme.colors.hover.opacity(0.45),
            flash_bg: theme.colors.accent.opacity(if theme.dark { 0.22 } else { 0.16 }),
            corner_radius: theme.radius.sm,
        }
    }
}

pub fn outline_row_background(
    surface: OutlineRowSurface,
    selected: bool,
    menu_target: bool,
    editing: bool,
    flash_k: Option<f32>,
) -> Option<Hsla> {
    let rest_bg = if selected {
        Some(surface.selected_bg)
    } else if menu_target {
        Some(surface.menu_target_bg)
    } else if editing {
        Some(surface.editing_bg)
    } else {
        None
    };
    match flash_k {
        Some(k) => {
            let k = k.clamp(0.0, 1.0);
            let flash = Rgba::from(surface.flash_bg);
            let rest = rest_bg.map(Rgba::from).unwrap_or(Rgba { r: flash.r, g: flash.g, b: flash.b, a: 0.0 });
            let a = rest.a + (flash.a - rest.a) * k;
            (a > 1e-4).then(|| {
                let r = (rest.r * rest.a * (1.0 - k) + flash.r * flash.a * k) / a;
                let g = (rest.g * rest.a * (1.0 - k) + flash.g * flash.a * k) / a;
                let b = (rest.b * rest.a * (1.0 - k) + flash.b * flash.a * k) / a;
                Hsla::from(Rgba { r, g, b, a })
            })
        }
        None => rest_bg,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlineUnderlay {
    pub top: f32,
    pub selected: bool,
    pub menu_target: bool,
    pub editing: bool,
    pub continuing_prev: bool,
    pub continuing_next: bool,
    pub interactive: bool,
    pub bg: Option<Hsla>,
    pub surface: OutlineRowSurface,
}

/// Column-width frameless underlay for selection, context-menu target, active editing,
/// flash, and hover. Never draws a border, stroke, or focus ring around the row.
pub fn outline_row_underlay(u: OutlineUnderlay) -> Div {
    let mut el = div().absolute().top(px(u.top)).bottom_0().left_0().right_0();
    if u.selected {
        let top_r = if u.continuing_prev { px(0.) } else { u.surface.corner_radius };
        let bottom_r = if u.continuing_next { px(0.) } else { u.surface.corner_radius };
        let corners = &mut el.style().corner_radii;
        corners.top_left = Some(top_r.into());
        corners.top_right = Some(top_r.into());
        corners.bottom_left = Some(bottom_r.into());
        corners.bottom_right = Some(bottom_r.into());
    } else if u.menu_target || u.editing || u.bg.is_some() || u.interactive {
        el = el.rounded(u.surface.corner_radius);
    }
    el.when_some(u.bg, |el, bg| el.bg(bg))
        .when(u.bg.is_none() && u.interactive, |el| el.group_hover("row", move |s| s.bg(u.surface.hover_bg)))
}

/// Resolve primary/secondary outline row ink consistently across light and dark themes.
pub fn outline_row_ink(
    theme: &Theme,
    completed: bool,
    complete_progress: Option<f32>,
    is_secondary: bool,
    selected: bool,
    editing_focused_note: bool,
) -> Hsla {
    let mut color = if completed { theme.colors.muted } else { theme.colors.text };
    if let Some(progress) = complete_progress {
        let from = if completed { theme.colors.text } else { theme.colors.muted };
        color = Hsla { a: from.a + (color.a - from.a) * progress, ..from.blend(Hsla { a: progress, ..color }) };
    }
    if is_secondary {
        color = theme.colors.muted;
    }
    if editing_focused_note {
        color = theme.colors.text;
    } else if selected && theme.dark && color == theme.colors.muted {
        // The dark block-selection wash is lighter than the paper.
        // Lift only secondary ink, not the wash or user markup.
        color = color.blend(theme.colors.text.opacity(0.16));
    }
    color
}

pub fn outline_checkbox_glyph(theme: &Theme, completed: bool) -> AnyElement {
    outline_checkbox_glyph_with_progress(theme, completed, None)
}

pub fn outline_checkbox_glyph_with_progress(theme: &Theme, completed: bool, progress: Option<f32>) -> AnyElement {
    Checkbox::new(completed).outline().size(theme.content.len(16.)).progress(progress).into_any_element()
}

pub fn outline_number_glyph(theme: &Theme, number: usize) -> AnyElement {
    div()
        .whitespace_nowrap()
        .font_family(theme.fonts.content)
        .text_size(px(theme.content.note.size))
        .text_color(theme.colors.muted)
        .child(format!("{number}."))
        .into_any_element()
}

pub fn outline_hover_dot_glyph(theme: &Theme) -> AnyElement {
    div()
        .size(px(theme.content.len(5.)))
        .rounded_full()
        .bg(theme.colors.faint)
        .opacity(0.)
        .group_hover("row", |s| s.opacity(1.))
        .into_any_element()
}

pub struct OutlineMarkerProps {
    pub id: ElementId,
    pub line_h: f32,
    pub top_offset: f32,
    pub align_end: bool,
    pub side_mirror_color: Option<Hsla>,
    pub unread: bool,
    pub checkbox_label: Option<&'static str>,
    pub checkbox_checked: bool,
    pub glyph: AnyElement,
}

/// Visual marker slot (`glyph` provided by caller) with optional side mirror ring,
/// checkbox accessibility metadata, and unread indicator pip.
pub fn outline_marker(theme: &Theme, props: OutlineMarkerProps) -> Stateful<Div> {
    let marker_width = outline_marker_width(&theme.content);
    let base = div()
        .id(props.id)
        .flex_none()
        .w(px(marker_width))
        .h(px(props.line_h))
        .when(props.top_offset != 0., |d| d.mt(px(props.top_offset)))
        .flex()
        .items_center()
        .when(props.align_end, |d| d.justify_end().pr(px(2.)))
        .when(!props.align_end, |d| d.justify_center())
        .when_some(props.side_mirror_color, |d, color| {
            let (left, top, side) = mirror_annotation_geometry(marker_width, props.line_h);
            d.relative().child(div().absolute().left(px(left)).top(px(top)).size(px(side)).rounded_full().border_1().border_color(color))
        })
        .cursor_pointer();

    if let Some(label) = props.checkbox_label {
        return base.role(gpui::Role::CheckBox).aria_label(label).aria_toggled(props.checkbox_checked.into()).child(props.glyph);
    }

    base.when(props.unread, |d| {
        d.relative()
            .child(div().absolute().top(px(props.line_h / 2. - 9.)).right(px(-3.)).size(px(7.)).rounded_full().bg(theme.colors.accent))
    })
    .child(props.glyph)
}

pub struct OutlineDisclosureProps {
    pub id: ElementId,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub glyph_size: f32,
    pub expanded: bool,
    pub angle_deg: f32,
    pub label: &'static str,
}

/// Gutter fold chevron button.
pub fn outline_disclosure(theme: &Theme, props: OutlineDisclosureProps) -> Stateful<Div> {
    // Keep the full first-line hit area even when the circular face is hidden.
    let diameter = props.width.min(props.height).min(16.);
    let glyph = svg().path(icon_path("chevron-right")).size(px(props.glyph_size.min(diameter - 3.))).text_color(theme.colors.muted);
    let face = div()
        .size(px(diameter))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(theme.colors.muted.opacity(0.55))
        .group_hover("fold-hit", |s| s.bg(theme.colors.hover).border_color(theme.colors.muted))
        .child(glyph.with_transformation(Transformation::rotate(radians(props.angle_deg.to_radians()))));
    div()
        .id(props.id)
        .group("fold-hit")
        .role(gpui::Role::Button)
        .aria_expanded(props.expanded)
        .aria_label(props.label)
        .absolute()
        .left(px(props.left))
        .top(px(props.top))
        .w(px(props.width))
        .h(px(props.height))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .opacity(0.)
        .group_hover("row", |s| s.opacity(1.))
        .child(face)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OutlineContentStyle {
    pub font_size: f32,
    pub line_h: f32,
    pub bold: bool,
    pub heading: bool,
    pub quote_bar: bool,
    pub code_surface: bool,
}

pub fn outline_row_content(theme: &Theme, style: OutlineContentStyle) -> Div {
    let mut d = div()
        .flex_1()
        .min_w_0()
        .pl(px(OUTLINE_MARKER_GAP))
        .flex()
        .flex_col()
        .font_family(if style.heading { theme.fonts.heading } else { theme.fonts.content })
        .text_size(px(style.font_size))
        .line_height(px(style.line_h))
        .when(style.bold, |d| d.font_weight(FontWeight::BOLD))
        .when(style.quote_bar, |d| d.border_l_2().border_color(theme.colors.quote_bar).pl(px(10.)))
        .when(style.code_surface, |d| d.ml(px(6.)).bg(theme.colors.code_bg).rounded(theme.radius.md).px_2().py(px(4.)));
    if style.heading {
        d.text_style().font_fallbacks = theme.heading_fallbacks();
    }
    d
}

pub fn outline_note_slot(theme: &Theme, note_line_h: f32, note: AnyElement) -> Div {
    let mut d = div()
        .pt(px(2.))
        .font_family(theme.fonts.content)
        .font_weight(FontWeight::NORMAL)
        .text_size(px(theme.content.note.size))
        .line_height(px(note_line_h))
        .child(note);
    // Clear any heading fallback inherited from an H1-H3 parent container.
    d.text_style().font_fallbacks = Some(gpui::FontFallbacks::from_fonts(Vec::new()));
    d
}

/// Primary text row paired with an optional inline trailing marks rail.
/// When `caption` is true (image bullet captions), applies note text size,
/// `note_line_h`, and muted ink.
pub fn outline_text_row(
    theme: &Theme,
    caption: bool,
    note_line_h: f32,
    text: AnyElement,
    inline_rail: impl IntoIterator<Item = AnyElement>,
) -> Div {
    div()
        .flex()
        .items_start()
        .when(caption, |d| d.text_size(px(theme.content.note.size)).line_height(px(note_line_h)).text_color(theme.colors.muted))
        .child(div().flex_1().min_w_0().child(text))
        .children(inline_rail)
}

pub struct OutlineRowProps<'a> {
    pub id: ElementId,
    pub depth: u16,
    pub top_pad: f32,
    pub bottom_pad: f32,
    pub section_gap: f32,
    pub grid: OutlineGrid,
    pub selected: bool,
    pub menu_target: bool,
    pub continuing_prev: bool,
    pub continuing_next: bool,
    pub editing: bool,
    pub interactive: bool,
    pub flash_k: Option<f32>,
    pub clip_progress: f32,
    pub est_height: f32,
    pub disclosure_gap: Option<(f32, f32)>,
    pub branch_start: Option<f32>,
    pub active_thread_level: Option<u16>,
    pub drop_indicator: Option<(f32, bool)>,
    pub chevron: Option<AnyElement>,
    pub marker: AnyElement,
    pub content: AnyElement,
    pub theme: &'a Theme,
}

/// Complete outline row presentation shell. Returns `Stateful<Div>` so the host
/// attaches pointer/drag/drop handlers without leaking tree/session types here.
pub fn outline_row(props: OutlineRowProps<'_>) -> Stateful<Div> {
    outline_row_with_motion(props, None)
}

/// Like [`outline_row`], applying an optional Paper [`MotionFrame`] for fold/unfold
/// opacity (`0.32 -> 1.0` on enter, `1.0 -> 0.0` on leave) and vertical settle (`8px -> 0`).
pub fn outline_row_with_motion(props: OutlineRowProps<'_>, motion: Option<MotionFrame>) -> Stateful<Div> {
    let theme = props.theme;
    let left = props.grid.row_left(props.depth);
    let surface = OutlineRowSurface::from_theme(theme);
    let bg = outline_row_background(surface, props.selected, props.menu_target, props.editing, props.flash_k);
    let continuing_top = props.selected && props.continuing_prev;
    let underlay = outline_row_underlay(OutlineUnderlay {
        top: if continuing_top { 0. } else { props.section_gap },
        selected: props.selected,
        menu_target: props.menu_target,
        editing: props.editing,
        continuing_prev: props.continuing_prev,
        continuing_next: props.continuing_next,
        interactive: props.interactive,
        bg,
        surface,
    });
    let drop_line = props.drop_indicator.map(|(x, below)| outline_drop_indicator(theme, x, below));
    let body = bullet_row_with(left, props.top_pad, props.bottom_pad).children(props.chevron).child(props.marker).child(props.content);
    let body = match motion {
        Some(frame) if !frame.is_settled() && frame.offset_px.abs() > 1e-3 => body.top(px(-frame.offset_px)),
        _ => body,
    };
    let row = div()
        .id(props.id)
        .group("row")
        .relative()
        .w_full()
        .child(underlay)
        .children(guide_segments(
            props.depth,
            props.grid,
            *theme,
            props.disclosure_gap,
            props.branch_start,
            props.active_thread_level,
            true,
        ))
        .child(body)
        .children(drop_line);
    if props.clip_progress < 1.0 {
        let opacity = motion.map_or(props.clip_progress, |frame| frame.opacity);
        row.opacity(opacity).max_h(px(props.est_height * props.clip_progress)).overflow_hidden()
    } else {
        row
    }
}

pub fn outline_query_chip(
    theme: &Theme,
    id: ElementId,
    expr: &str,
    empty_label: &'static str,
    min_h: f32,
    note_h: f32,
    count_label: Option<String>,
) -> Stateful<Div> {
    let label = div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(theme.content.note.size))
        .when(!expr.is_empty(), |d| d.font_weight(FontWeight::SEMIBOLD))
        .text_color(if expr.is_empty() { theme.colors.muted } else { theme.colors.text })
        .child(if expr.is_empty() { empty_label.to_string() } else { expr.to_string() });
    div().id(id).min_h(px(min_h)).font_weight(FontWeight::NORMAL).flex().items_center().max_w_full().child(
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .max_w_full()
            .px(px(4.))
            .py(px(2.))
            .rounded(theme.radius.sm)
            .line_height(px(note_h.max(20.)))
            .cursor_text()
            .hover(|s| s.bg(theme.colors.hover))
            .child(icon("search", SM, theme.colors.accent))
            .child(label)
            .children(count_label.map(|count| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .whitespace_nowrap()
                    .text_size(theme.font_size.xs)
                    .text_color(theme.colors.muted)
                    .child(div().w(px(1.)).h(px((note_h * 0.55).round())).bg(theme.colors.divider))
                    .child(count)
            })),
    )
}

pub fn outline_query_empty(theme: &Theme, res_line_h: f32, pad_v: f32, label: &'static str) -> AnyElement {
    div()
        .py(px(pad_v))
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(theme.content.note.size))
        .line_height(px(res_line_h))
        .text_color(theme.colors.muted)
        .child(label)
        .into_any_element()
}

pub fn outline_query_hit_marker(
    theme: &Theme,
    id: ElementId,
    is_todo: bool,
    hit_done: bool,
    res_line_h: f32,
    snippet: SharedString,
) -> Stateful<Div> {
    let base = div().id(id).flex_none().w(px(16.)).h(px(res_line_h)).flex().items_center().justify_center();
    if is_todo {
        base.role(gpui::Role::CheckBox)
            .aria_label(snippet)
            .aria_toggled(hit_done.into())
            .cursor_pointer()
            .child(Checkbox::new(hit_done).outline())
    } else {
        base.child(div().size(px(5.)).rounded_full().bg(if hit_done { theme.colors.faint } else { theme.colors.muted }))
    }
}

pub fn outline_query_hit_row(
    theme: &Theme,
    id: ElementId,
    hit_done: bool,
    res_line_h: f32,
    pad_v: f32,
    marker: AnyElement,
    snippet: SharedString,
    source: AnyElement,
) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .py(px(pad_v))
        .px(px(4.))
        .rounded(theme.radius.sm)
        .cursor_pointer()
        .hover(|s| s.bg(theme.colors.hover))
        .child(marker)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(theme.content.note.size))
                .line_height(px(res_line_h))
                .text_color(if hit_done { theme.colors.muted } else { theme.colors.text })
                .when(hit_done, |d| d.line_through())
                .child(snippet),
        )
        .child(source)
}

pub fn outline_query_results_container(theme: &Theme, top: f32, gap: f32, rows: Vec<AnyElement>, footer: Option<AnyElement>) -> AnyElement {
    div()
        .mt(px(top))
        .font_weight(FontWeight::NORMAL)
        .pl_2()
        .border_l_1()
        .border_color(theme.colors.guide)
        .flex()
        .flex_col()
        .gap(px(gap))
        .children(rows)
        .children(footer)
        .into_any_element()
}

pub fn outline_editor_placeholder(theme: &Theme, label: SharedString) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(theme.colors.faint)
        .child(label)
}

pub fn outline_empty_display_row(height: f32, reading_mode: bool, placeholder: Option<AnyElement>) -> Div {
    div()
        .relative()
        .w_full()
        .h(px(height))
        .when(!reading_mode, |d| d.cursor_text())
        .when(reading_mode, |d| d.cursor_default())
        .children(placeholder)
}

pub fn outline_math_preview_strip(theme: &Theme, items: Vec<AnyElement>) -> Div {
    div()
        .mt(px(2.))
        .mb(px(2.))
        .px_2()
        .py(px(4.))
        .rounded(theme.radius.md)
        .bg(theme.colors.code_bg)
        .flex()
        .flex_wrap()
        .items_center()
        .gap_4()
        .children(items)
}

/// Single formula + optional warning badge entry inside [`outline_math_preview_strip`].
pub fn outline_math_preview_item(math_el: AnyElement, badge: Option<AnyElement>) -> Div {
    div().flex().items_center().gap(px(4.)).child(math_el).children(badge)
}

/// Display-mode math row (`$$...$$`) aligned according to [`MathAlign`], with an optional
/// trailing warning badge.
pub fn outline_display_math_row(
    id: impl Into<ElementId>,
    align: MathAlign,
    math_el: AnyElement,
    badge: Option<AnyElement>,
) -> Stateful<Div> {
    let row = div().id(id).w_full().flex().py_1().child(div().flex().items_center().gap(px(6.)).child(math_el).children(badge));
    match align {
        MathAlign::Center => row.justify_center(),
        MathAlign::Left => row.justify_start(),
    }
}

/// Inline-mode math slot (`$...$`) baseline-aligned inside a line of height `line_h`.
pub fn outline_inline_math_slot(id: impl Into<ElementId>, line_h: Pixels, pad: Pixels, math_el: AnyElement) -> Stateful<Div> {
    div().id(id).min_h(line_h).flex().flex_col().justify_end().pb(pad).px(px(1.)).child(math_el)
}

/// Pair an inline math slot with an optional warning badge aligned to the text line.
pub fn outline_inline_math_with_badge(math_hit: AnyElement, badge: Option<AnyElement>, line_h: Pixels, extra_depth: Pixels) -> AnyElement {
    if let Some(badge) = badge {
        div()
            .flex()
            .items_end()
            .gap(px(1.))
            .child(math_hit)
            .child(div().pb(extra_depth).h(line_h).flex().items_center().child(badge))
            .into_any_element()
    } else {
        math_hit
    }
}

/// Frameless editor container: full width, zero border/stroke, no focus ring.
pub fn outline_editor_frame(editor: AnyElement, strip: Option<AnyElement>) -> Div {
    div().w_full().child(editor).children(strip)
}

pub struct OutlinePlainEditorProps {
    pub content: AnyElement,
    pub layout: TextLayout,
    pub text_len: usize,
    pub sel: Range<usize>,
    pub caret: usize,
    pub marked: Option<Range<usize>>,
    pub caret_color: Hsla,
    pub sel_color: Hsla,
    pub focus: FocusHandle,
    pub reveal_caret: bool,
}

/// Plain (non-math-segmented) inline outline text editor overlay.
/// Wraps a caller-rendered text element (`content`) and paints selection,
/// IME marked range, active 2px caret, and optional autoscroll reveal.
pub fn outline_plain_editor(
    props: OutlinePlainEditorProps,
    on_painted: impl FnOnce(TextLayout, Bounds<Pixels>, Option<Pixels>, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let layout = props.layout;
    let text_len = props.text_len;
    let reveal_layout = props.reveal_caret.then(|| layout.clone());
    let sel = props.sel;
    let caret = props.caret;
    let marked = props.marked;
    let caret_color = props.caret_color;
    let sel_color = props.sel_color;
    let focus = props.focus;
    div()
        .relative()
        .w_full()
        .child(props.content)
        .child(
            canvas(
                move |_, window, _| {
                    if let Some(layout) = reveal_layout {
                        if let Some(point) = layout.position_for_index(caret.min(text_len)) {
                            window.request_autoscroll(Bounds::new(point, gpui::size(px(1.), layout.line_height())));
                        }
                    }
                },
                move |bounds, _, window, cx| {
                    let lh = layout.line_height();
                    let pos = |ix: usize| layout.position_for_index(ix.min(text_len));
                    let caret_center_y = pos(caret).map(|p| p.y + lh * 0.5);
                    if !sel.is_empty() {
                        if let (Some(a), Some(b)) = (pos(sel.start), pos(sel.end)) {
                            paint_selection(a, b, lh, bounds, sel_color, window);
                        }
                    }
                    if let Some(m) = &marked {
                        if let (Some(a), Some(b)) = (pos(m.start), pos(m.end)) {
                            paint_selection(a, b, lh, bounds, sel_color.opacity(0.5), window);
                        }
                    }
                    if sel.is_empty() && focus.is_focused(window) {
                        if let Some(p) = pos(caret) {
                            window.paint_quad(fill(
                                Bounds::new(point(p.x - px(0.5), p.y + lh * 0.12), gpui::size(px(2.), lh * 0.76)),
                                caret_color,
                            ));
                        }
                    }
                    on_painted(layout, bounds, caret_center_y, window, cx);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{ThemeOptions, ThemeRegistry, CONTENT_SIZES};
    use gpui::{Refineable, Style};

    fn resolved(mut el: Div) -> Style {
        let mut style = Style::default();
        style.refine(el.style());
        style
    }

    fn assert_frameless(style: &Style) {
        assert_eq!(style.border_widths.top, px(0.).into());
        assert_eq!(style.border_widths.right, px(0.).into());
        assert_eq!(style.border_widths.bottom, px(0.).into());
        assert_eq!(style.border_widths.left, px(0.).into());
        assert!(style.box_shadow.is_empty());
        assert_eq!(style.inset.left, px(0.).into());
        assert_eq!(style.inset.right, px(0.).into());
    }

    #[test]
    fn selected_and_editing_underlays_stay_frameless_full_width_across_all_themes() {
        let registry = ThemeRegistry::builtin();
        for entry in registry.themes() {
            let theme = registry.resolve(&ThemeOptions { theme: entry.id, dark: entry.dark, ..Default::default() });
            let surface = OutlineRowSurface::from_theme(&theme);
            assert!(surface.editing_bg.a > 0. && surface.editing_bg.a < surface.selected_bg.a, "{}", entry.id);
            assert!(surface.hover_bg.a > 0. && surface.hover_bg.a < surface.editing_bg.a, "{}", entry.id);

            let selected_isolated = resolved(outline_row_underlay(OutlineUnderlay {
                top: 3.,
                selected: true,
                menu_target: false,
                editing: false,
                continuing_prev: false,
                continuing_next: false,
                interactive: true,
                bg: outline_row_background(surface, true, false, false, None),
                surface,
            }));
            assert_frameless(&selected_isolated);
            assert_eq!(selected_isolated.background, Some(surface.selected_bg.into()));
            assert_eq!(selected_isolated.corner_radii.top_left, theme.radius.sm.into());
            assert_eq!(selected_isolated.corner_radii.bottom_left, theme.radius.sm.into());

            let selected_middle = resolved(outline_row_underlay(OutlineUnderlay {
                top: 0.,
                selected: true,
                menu_target: false,
                editing: false,
                continuing_prev: true,
                continuing_next: true,
                interactive: true,
                bg: outline_row_background(surface, true, false, false, None),
                surface,
            }));
            assert_frameless(&selected_middle);
            assert_eq!(selected_middle.inset.top, px(0.).into());
            assert_eq!(selected_middle.corner_radii.top_left, px(0.).into());
            assert_eq!(selected_middle.corner_radii.bottom_right, px(0.).into());

            let menu_target = resolved(outline_row_underlay(OutlineUnderlay {
                top: 0.,
                selected: false,
                menu_target: true,
                editing: true,
                continuing_prev: false,
                continuing_next: false,
                interactive: true,
                bg: outline_row_background(surface, false, true, true, None),
                surface,
            }));
            assert_frameless(&menu_target);
            assert_eq!(menu_target.background, Some(surface.menu_target_bg.into()));
            assert_eq!(menu_target.corner_radii.top_left, theme.radius.sm.into());
            assert_eq!(menu_target.corner_radii.bottom_right, theme.radius.sm.into());

            let editing = resolved(outline_row_underlay(OutlineUnderlay {
                top: 0.,
                selected: false,
                menu_target: false,
                editing: true,
                continuing_prev: false,
                continuing_next: false,
                interactive: true,
                bg: outline_row_background(surface, false, false, true, None),
                surface,
            }));
            assert_frameless(&editing);
            assert_eq!(editing.background, Some(surface.editing_bg.into()));
            assert_eq!(editing.corner_radii.top_left, theme.radius.sm.into());

            let flashed = resolved(outline_row_underlay(OutlineUnderlay {
                top: 0.,
                selected: false,
                menu_target: false,
                editing: false,
                continuing_prev: false,
                continuing_next: false,
                interactive: false,
                bg: outline_row_background(surface, false, false, false, Some(1.0)),
                surface,
            }));
            assert_frameless(&flashed);
            assert_eq!(flashed.corner_radii.top_left, theme.radius.sm.into());
            assert_eq!(flashed.corner_radii.bottom_right, theme.radius.sm.into());
        }
    }

    #[test]
    fn outline_editor_frame_has_no_border_or_focus_ring() {
        let frame = resolved(outline_editor_frame(div().into_any_element(), None));
        assert_eq!(frame.size.width, gpui::relative(1.).into());
        assert_eq!(frame.background, None);
        assert_eq!(frame.border_widths.top, px(0.).into());
        assert_eq!(frame.border_widths.right, px(0.).into());
        assert_eq!(frame.border_widths.bottom, px(0.).into());
        assert_eq!(frame.border_widths.left, px(0.).into());
        assert!(frame.box_shadow.is_empty());
    }

    #[test]
    fn dark_and_light_ink_contrast_keeps_notes_and_selected_secondary_text_legible() {
        for theme in [Theme::light(), Theme::dark()] {
            assert_eq!(outline_row_ink(&theme, false, None, false, false, false), theme.colors.text);
            assert_eq!(outline_row_ink(&theme, true, None, false, false, false), theme.colors.muted);
            assert_eq!(outline_row_ink(&theme, false, None, true, false, true), theme.colors.text);
            let sel_note = outline_row_ink(&theme, false, None, true, true, false);
            assert_ne!(sel_note, theme.colors.bg);
            if theme.dark {
                assert!(sel_note.l > theme.colors.muted.l);
            } else {
                assert_eq!(sel_note, theme.colors.muted);
            }
        }
    }

    #[test]
    fn title_and_first_row_share_a_text_edge_without_starving_a_split_pane() {
        for size in CONTENT_SIZES {
            let c = ContentMetrics::from_base(f32::from(size));
            for column in [320., 390., 960.] {
                assert_eq!(title_inset(column, &c), OutlineGrid::new(column, &c).left(0) + outline_marker_width(&c) + OUTLINE_MARKER_GAP);
            }
        }
        assert_eq!(title_inset(160., &ContentMetrics::from_base(24.)), PAD_X);
    }

    #[test]
    fn outline_dot_and_content_styles_remain_purely_visual() {
        for theme in [Theme::light(), Theme::dark()] {
            let h1_dot =
                resolved(outline_dot(theme, &theme.content, OutlineDotStyle { size: 9., primary_ink: true, ..Default::default() }));
            assert_eq!(h1_dot.size.width, px(theme.content.len(17.)).into());

            let quote_content = resolved(outline_row_content(
                &theme,
                OutlineContentStyle {
                    font_size: theme.content.body.size,
                    line_h: theme.content.body.line_height,
                    quote_bar: true,
                    ..Default::default()
                },
            ));
            assert_eq!(quote_content.border_widths.left, px(2.).into());

            let code_content = resolved(outline_row_content(
                &theme,
                OutlineContentStyle {
                    font_size: theme.content.code.size,
                    line_h: theme.content.code.line_height,
                    code_surface: true,
                    ..Default::default()
                },
            ));
            assert_eq!(code_content.background, Some(theme.colors.code_bg.into()));
        }
    }

    #[test]
    fn disclosure_interrupts_only_the_nearest_spine_inside_the_first_line() {
        let mut theme = Theme::light();
        for size in CONTENT_SIZES {
            theme.content = ContentMetrics::from_base(f32::from(size));
            let (_, width, _) = fold_chevron_geometry(PAD_X, &theme.content);
            for metric in [theme.content.body, theme.content.h1, theme.content.code] {
                let (start, end) = disclosure_gap(metric.top_pad, metric.line_height, width);
                assert!(start >= metric.top_pad && end <= metric.top_pad + metric.line_height);
                assert_eq!(start + end, 2. * metric.top_pad + metric.line_height);
                let gap = Some((start, end));
                let grid = OutlineGrid::new(320., &theme.content);
                assert_eq!(guide_segments(3, grid, theme, gap, None, None, true).count(), 5);
                assert_eq!(indent_guides(0, grid, theme, gap, None, None).count(), 0);
                assert_eq!(indent_guides(3, grid, theme, None, None, None).count(), 3);
                assert_eq!(indent_guides(3, grid, theme, gap, None, None).count(), 4);
                assert_eq!(indent_guides(3, grid, theme, gap, Some(end), None).count(), 5);
            }
        }
    }

    #[test]
    fn mirror_annotation_geometry_leaves_the_marker_unread_pip_and_text_clear() {
        for size in CONTENT_SIZES {
            let content = ContentMetrics::from_base(f32::from(size));
            let width = outline_marker_width(&content);
            for spacing in LineSpacing::ALL {
                let h = spacing.scale_line_h(content.body.line_height);
                let (left, top, side) = mirror_annotation_geometry(width, h);
                assert_eq!((left - width, width + OUTLINE_MARKER_GAP - left - side), (1., 1.));
                let unread_bottom = h * 0.5 - 9. + 7.;
                assert!(top >= unread_bottom + 2. && top + side <= h);
            }
        }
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
