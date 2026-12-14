//! Pure text layout & selection geometry helpers used by rich node editors and `TextField`.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    fill, point, px, size, App, Bounds, Corners, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels, Point,
    SharedString, StyledText, TextLayout, TextRun, TransformationMatrix, Window,
};

use crate::text::rich::EditMap;
use crate::text::segmented::SegmentedLayout;
use crate::ui::icons;

/// Leading icon painted inside an inline capsule without shifting display glyph bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillIcon {
    Calendar,
    Clock,
}

impl PillIcon {
    pub fn icon_path(self) -> SharedString {
        icons::path(match self {
            Self::Calendar => "calendar",
            Self::Clock => "clock",
        })
    }
}

/// Outer clear gutter outside each exposed rounded pill cap so adjacent glyphs never touch.
pub const PILL_OUTER_GAP: Pixels = px(1.);
/// Horizontal padding inside each exposed rounded pill cap.
pub const PILL_CAP_PAD_X: Pixels = px(2.);

/// Returns `(icon_size, icon_text_gap, total_left_advance)` for a capsule's leading icon.
pub fn pill_icon_metrics(font_size: Pixels) -> (Pixels, Pixels, Pixels) {
    let icon = (font_size * 0.76).round().max(px(10.));
    let gap = (font_size * 0.22).round().max(px(3.));
    let pad_left = px(1.);
    (icon, gap, pad_left + icon + gap)
}

/// Leading capsule icon at byte 0 of `pills`, when the pill's left cap is open.
pub fn leading_pill_icon(pills: &[PillSpan]) -> Option<(PillIcon, Hsla)> {
    pills.iter().find(|p| p.disp_range.start == 0 && p.cap_left).and_then(|p| p.icon)
}

/// Horizontal layout space reserved before byte `0` of a token for an exposed left pill cap
/// (outer gutter + inner pill pad + optional leading icon advance).
pub fn pill_left_reserve(pills: &[PillSpan], font_size: Pixels) -> Pixels {
    if pills.iter().any(|p| p.disp_range.start == 0 && p.cap_left) {
        let icon_adv = leading_pill_icon(pills).map_or(px(0.), |_| pill_icon_metrics(font_size).2);
        PILL_OUTER_GAP + PILL_CAP_PAD_X + icon_adv
    } else {
        px(0.)
    }
}

/// Horizontal layout space reserved after `token_len` for an exposed right pill cap
/// (inner pill pad + outer gutter).
pub fn pill_right_reserve(pills: &[PillSpan], token_len: usize) -> Pixels {
    if token_len > 0 && pills.iter().any(|p| p.disp_range.end == token_len && p.cap_right) {
        PILL_CAP_PAD_X + PILL_OUTER_GAP
    } else {
        px(0.)
    }
}

/// Rounded background pill underlay for folded inline links, tags, and dates.
#[derive(Clone, Debug, PartialEq)]
pub struct PillSpan {
    pub disp_range: Range<usize>,
    pub bg: Hsla,
    pub cap_left: bool,
    pub cap_right: bool,
    pub icon: Option<(PillIcon, Hsla)>,
}

impl PillSpan {
    pub fn new(disp_range: Range<usize>, bg: Hsla) -> Self {
        Self { disp_range, bg, cap_left: true, cap_right: true, icon: None }
    }

    pub fn with_icon(mut self, icon: PillIcon, color: Hsla) -> Self {
        self.icon = Some((icon, color));
        self
    }
}

/// Active editor layout: zero-overhead `Plain` `TextLayout` when no folded math
/// formula exists on the edited row, or `Segmented` multi-segment layout otherwise.
#[derive(Clone)]
pub enum EditLayout {
    Plain { layout: TextLayout, bounds: Bounds<Pixels> },
    Segmented(Rc<SegmentedLayout>),
}

impl EditLayout {
    pub fn bounds(&self) -> Bounds<Pixels> {
        match self {
            Self::Plain { bounds, .. } => *bounds,
            Self::Segmented(seg) => seg.bounds(),
        }
    }

    pub fn base_line_height(&self) -> Pixels {
        match self {
            Self::Plain { layout, .. } => layout.line_height(),
            Self::Segmented(seg) => seg.line_height,
        }
    }

    pub fn position_for_raw(&self, raw_ix: usize, map: &EditMap) -> Option<(Point<Pixels>, Pixels)> {
        match self {
            Self::Plain { layout, .. } => {
                let disp = map.to_display(raw_ix).min(layout.len());
                layout.position_for_index(disp).map(|p| (p, layout.line_height()))
            }
            Self::Segmented(seg) => seg.position_for_raw(raw_ix, map),
        }
    }

    /// Bounding box enclosing a non-empty raw byte selection `sel_raw` in window coordinates
    /// (for anchoring floating selection toolbars across both `Plain` and `Segmented` editors).
    pub fn selection_bounds(&self, sel_raw: &Range<usize>, map: &EditMap) -> Option<Bounds<Pixels>> {
        if sel_raw.is_empty() {
            return None;
        }
        let (start, start_lh) = self.position_for_raw(sel_raw.start, map)?;
        let (end, end_lh) = self.position_for_raw(sel_raw.end, map)?;
        let editor_bounds = self.bounds();
        if (end.y - start.y).abs() < px(1.) {
            let left = start.x.min(end.x);
            let right = start.x.max(end.x).max(left + px(1.));
            Some(Bounds::from_corners(point(left, start.y), point(right, start.y + start_lh.max(end_lh))))
        } else {
            let top = start.y.min(end.y);
            let bottom = (start.y + start_lh).max(end.y + end_lh);
            Some(Bounds::from_corners(point(editor_bounds.left(), top), point(editor_bounds.right(), bottom)))
        }
    }

    pub fn index_for_point(&self, p: Point<Pixels>, caret_snap: bool, map: &EditMap, raw_len: usize) -> usize {
        match self {
            Self::Plain { layout, .. } => {
                let ix = match if caret_snap { caret_index_for_position(layout, p) } else { layout.index_for_position(p) } {
                    Ok(i) | Err(i) => i,
                };
                map.to_raw(ix).min(raw_len)
            }
            Self::Segmented(seg) => seg.index_for_point(p, caret_snap, map, raw_len),
        }
    }

    pub fn display_index_at_point(&self, p: Point<Pixels>) -> Option<usize> {
        match self {
            Self::Plain { layout, .. } => layout.index_for_position(p).ok(),
            Self::Segmented(seg) => seg.display_index_at_point(p),
        }
    }

    pub fn link_at_point(&self, p: Point<Pixels>, map: &EditMap) -> Option<Range<usize>> {
        match self {
            Self::Plain { layout, .. } => {
                let ix = layout.index_for_position(p).ok()?;
                map.atom_at_display(ix).or_else(|| map.atom_at_display(ix + 1))
            }
            Self::Segmented(seg) => seg.link_at_point(p, map),
        }
    }

    pub fn math_at_point(&self, p: Point<Pixels>) -> Option<Range<usize>> {
        match self {
            Self::Plain { .. } => None,
            Self::Segmented(seg) => seg.math_at_point(p),
        }
    }

    pub fn math_anchor_bounds(&self, raw_start: usize) -> Option<(Pixels, Pixels, Pixels)> {
        match self {
            Self::Plain { .. } => None,
            Self::Segmented(seg) => seg.math_anchor_bounds(raw_start),
        }
    }

    pub fn move_y(&self, text: &str, caret: usize, dy: Pixels, map: &EditMap) -> Option<usize> {
        match self {
            Self::Plain { layout, bounds } => layout_move_y(text, caret, dy, map, layout, *bounds),
            Self::Segmented(seg) => seg.move_y(text, caret, dy, map),
        }
    }

    pub fn visual_line_edge(&self, text: &str, caret: usize, map: &EditMap, forward: bool) -> usize {
        match self {
            Self::Plain { layout, bounds } => visual_line_edge(text, caret, map, Some(layout), Some(*bounds), forward),
            Self::Segmented(seg) => seg.visual_line_edge(text, caret, map, forward),
        }
    }
}

/// Start or end byte offset of the `\n`-delimited logical line containing `caret`.
pub fn logical_line_edge(text: &str, caret: usize, forward: bool) -> usize {
    let caret = caret.min(text.len());
    if forward {
        text[caret..].find('\n').map_or(text.len(), |n| caret + n)
    } else {
        text[..caret].rfind('\n').map_or(0, |n| n + 1)
    }
}

/// Start or end raw byte offset of the visual line containing `caret` (falling
/// back to the logical line when no `TextLayout` has painted yet).
pub fn visual_line_edge(
    text: &str,
    caret: usize,
    map: &crate::text::rich::EditMap,
    layout: Option<&TextLayout>,
    bounds: Option<Bounds<Pixels>>,
    forward: bool,
) -> usize {
    if text.is_empty() {
        return 0;
    }
    if let (Some(layout), Some(bounds)) = (layout, bounds) {
        let disp = map.to_display(caret.min(text.len()));
        if let Some(pos) = layout.position_for_index(disp) {
            let lh = layout.line_height();
            let x = if forward { bounds.right() + px(1.) } else { bounds.left() - px(1.) };
            let ix = match layout.index_for_position(point(x, pos.y + lh * 0.5)) {
                Ok(i) | Err(i) => i,
            };
            return map.to_raw(ix).min(text.len());
        }
    }
    map.snap(logical_line_edge(text, caret, forward), forward)
}

fn layout_move_y_at(disp_caret: usize, offset_y: Pixels, layout: &TextLayout, bounds: Bounds<Pixels>) -> Option<usize> {
    let pos = layout.position_for_index(disp_caret)?;
    let target_y = pos.y + layout.line_height() * 0.5 + offset_y;
    if target_y < bounds.top() || target_y > bounds.bottom() {
        return None;
    }
    Some(match layout.index_for_position(point(pos.x, target_y)) {
        Ok(i) | Err(i) => i,
    })
}

/// Move `caret` vertically by `offset_y` pixels inside a plain (unmapped) `layout`;
/// returns `None` when `offset_y` leaves `bounds` vertically.
pub fn plain_layout_move_y(caret: usize, offset_y: Pixels, layout: &TextLayout, bounds: Bounds<Pixels>, raw_len: usize) -> Option<usize> {
    layout_move_y_at(caret.min(raw_len), offset_y, layout, bounds).map(|ix| ix.min(raw_len))
}

/// Move `caret` vertically by `offset_y` pixels inside `layout`; returns `None`
/// when `offset_y` leaves `bounds` vertically.
pub fn layout_move_y(
    text: &str,
    caret: usize,
    offset_y: Pixels,
    map: &crate::text::rich::EditMap,
    layout: &TextLayout,
    bounds: Bounds<Pixels>,
) -> Option<usize> {
    let disp = map.to_display(caret.min(text.len()));
    let ix = layout_move_y_at(disp, offset_y, layout, bounds)?;
    Some(map.to_raw(ix).min(text.len()))
}

/// Like `TextLayout::index_for_position`, but a point past the middle of a
/// glyph snaps to the boundary after it, as macOS text views do.
pub fn caret_index_for_position(layout: &TextLayout, p: Point<Pixels>) -> Result<usize, usize> {
    let hit = layout.index_for_position(p);
    let Ok(ix) = hit else { return hit };
    let (Some(line), Some(left)) = (layout.line_layout_for_index(ix), layout.position_for_index(ix)) else {
        return hit;
    };
    let line_start = layout.text()[..ix].rfind('\n').map_or(0, |n| n + 1);
    let unwrapped = &line.unwrapped_layout;
    let mut glyphs = unwrapped.runs.iter().flat_map(|r| r.glyphs.iter());
    let Some(glyph) = glyphs.by_ref().find(|g| g.index == ix - line_start) else {
        return hit;
    };
    let (next_ix, next_x) = glyphs.find(|g| g.index > glyph.index).map_or((unwrapped.len, unwrapped.width), |g| (g.index, g.position.x));
    if p.x - left.x > (next_x - glyph.position.x) / 2. {
        Ok(line_start + next_ix)
    } else {
        hit
    }
}

pub fn paint_selection(a: Point<Pixels>, b: Point<Pixels>, lh: Pixels, bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    if (a.y - b.y).abs() < px(1.) {
        window.paint_quad(fill(Bounds::from_corners(a, point(b.x, b.y + lh)), color));
        return;
    }
    window.paint_quad(fill(Bounds::from_corners(a, point(bounds.right(), a.y + lh)), color));
    if b.y > a.y + lh {
        window.paint_quad(fill(Bounds::from_corners(point(bounds.left(), a.y + lh), point(bounds.right(), b.y)), color));
    }
    window.paint_quad(fill(Bounds::from_corners(point(bounds.left(), b.y), point(b.x, b.y + lh)), color));
}

/// A low stroke of ink centred on the text, not the full row (which may
/// also contain a tall formula). Only the paint extends beyond glyph edges.
pub(super) struct AnnotationBand {
    inset: Pixels,
    height: Pixels,
    radius: Pixels,
}

impl AnnotationBand {
    pub(super) fn new(font: Pixels, line: Pixels, radius: Pixels) -> Self {
        let natural = if font > px(0.) { (font * 1.25).round() } else { line - px(4.) };
        let height = natural.min(line - px(2.)).max(px(1.));
        let inset = ((line - height) * 0.5).floor().max(px(0.));
        Self { inset, height, radius: radius.min(height * 0.5) }
    }

    #[cfg(test)]
    fn geometry(&self, y: Pixels, x: Range<Pixels>, caps: [bool; 2]) -> (Bounds<Pixels>, Corners<Pixels>) {
        let left = x.start - if caps[0] { px(2.) } else { px(0.) };
        let right = x.end + if caps[1] { px(2.) } else { px(0.) };
        let radius = self.radius.min((right - left) * 0.5);
        let [l, r] = caps.map(|cap| if cap { radius } else { px(0.) });
        let bounds = Bounds::new(point(left, y + self.inset), size(right - left, self.height));
        (bounds, Corners { top_left: l, top_right: r, bottom_right: r, bottom_left: l })
    }

    pub(crate) fn exact_bounds(&self, y: Pixels, x: Range<Pixels>, caps: [bool; 2]) -> (Bounds<Pixels>, Corners<Pixels>) {
        let radius = self.radius.min((x.end - x.start) * 0.5).max(px(0.));
        let [l, r] = caps.map(|cap| if cap { radius } else { px(0.) });
        let bounds = Bounds::new(point(x.start, y + self.inset), size((x.end - x.start).max(px(0.)), self.height));
        (bounds, Corners { top_left: l, top_right: r, bottom_right: r, bottom_left: l })
    }

    pub(crate) fn paint_bounds(&self, y: Pixels, x: Range<Pixels>, caps: [bool; 2], bg: Hsla, window: &mut Window) {
        let (bounds, corners) = self.exact_bounds(y, x, caps);
        window.paint_quad(fill(bounds, bg).corner_radii(corners));
    }
}

pub(crate) fn paint_pill_icon(
    icon: PillIcon,
    x: Pixels,
    y: Pixels,
    font_size: Pixels,
    line_height: Pixels,
    color: Hsla,
    window: &mut Window,
    cx: &App,
) {
    let (icon_size, _, _) = pill_icon_metrics(font_size);
    let band_height =
        if font_size > px(0.) { (font_size * 1.25).round() } else { line_height - px(4.) }.min(line_height - px(2.)).max(px(1.));
    let band_inset = ((line_height - band_height) * 0.5).floor().max(px(0.));
    let icon_y = y + band_inset + ((band_height - icon_size) * 0.5).floor();
    let icon_bounds = Bounds::new(point(x + px(1.), icon_y), size(icon_size, icon_size));
    let _ = window.paint_svg(icon_bounds, icon.icon_path(), None, TransformationMatrix::unit(), color, cx);
}

/// Paint underlays without changing glyph advances, selection or hit testing.
/// Assumes callers wrapping multi-token text (`render_rich_pieces_with`) have reserved
/// [`pill_left_reserve`] and [`pill_right_reserve`] around tokens with exposed outer caps.
pub fn paint_pills(layout: &TextLayout, pills: &[PillSpan], radius: Pixels, window: &mut Window, cx: &App) {
    if pills.is_empty() {
        return;
    }
    let bounds = layout.bounds();
    let lh = layout.line_height();
    let has_outer_icon_at_0 = leading_pill_icon(pills).is_some();
    let mut logical_start = 0usize;
    let mut y = bounds.origin.y;
    for line in layout.line_layouts() {
        let font_size = line.unwrapped_layout.font_size;
        let band = AnnotationBand::new(font_size, lh, radius);
        let mut sub_start = 0usize;
        let sub_ends = line.wrap_boundaries().iter().map(|wb| line.runs()[wb.run_ix].glyphs[wb.glyph_ix].index).chain([line.len()]);
        for sub_end in sub_ends {
            let abs_start = logical_start + sub_start;
            let abs_end = logical_start + sub_end;
            for pill in pills {
                let s = pill.disp_range.start.max(abs_start);
                let e = pill.disp_range.end.min(abs_end);
                if s < e {
                    let line_x0 = line.unwrapped_layout.x_for_index(sub_start);
                    let mut x0 = bounds.origin.x + line.unwrapped_layout.x_for_index(s - logical_start) - line_x0;
                    let mut x1 = bounds.origin.x + line.unwrapped_layout.x_for_index(e - logical_start) - line_x0;
                    let owns_left_cap =
                        s == 0 && pill.disp_range.start == 0 && pill.cap_left && (pill.icon.is_some() || !has_outer_icon_at_0);
                    if owns_left_cap {
                        let icon_adv = pill.icon.map_or(px(0.), |_| pill_icon_metrics(font_size).2);
                        x0 -= icon_adv + PILL_CAP_PAD_X;
                    }
                    let owns_right_cap = e == abs_end && e == pill.disp_range.end && pill.cap_right;
                    if owns_right_cap {
                        x1 += PILL_CAP_PAD_X;
                    }
                    if x1 > x0 {
                        let left_cap = s > pill.disp_range.start || pill.cap_left;
                        let right_cap = e < pill.disp_range.end || pill.cap_right;
                        band.paint_bounds(y, x0..x1, [left_cap, right_cap], pill.bg, window);
                        if owns_left_cap {
                            if let Some((icon, color)) = pill.icon {
                                paint_pill_icon(icon, x0 + PILL_CAP_PAD_X, y, font_size, lh, color, window, cx);
                            }
                        }
                    }
                }
            }
            sub_start = sub_end;
            y += lh;
        }
        logical_start += line.len() + 1;
    }
}

/// `StyledText` wrapper that paints rounded `PillSpan` underlays before glyph ink.
pub struct PilledText {
    styled: StyledText,
    pills: Vec<PillSpan>,
    radius: Pixels,
}

impl PilledText {
    pub fn new(text: impl Into<SharedString>, runs: Vec<TextRun>, pills: Vec<PillSpan>, radius: Pixels) -> Self {
        Self { styled: StyledText::new(text).with_runs(runs), pills, radius }
    }

    pub fn layout(&self) -> &TextLayout {
        self.styled.layout()
    }
}

impl Element for PilledText {
    type RequestLayoutState = <StyledText as Element>::RequestLayoutState;
    type PrepaintState = <StyledText as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.styled.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled.prepaint(id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        paint_pills(self.styled.layout(), &self.pills, self.radius, window, cx);
        self.styled.paint(id, inspector_id, bounds, request_layout, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::rich::EditMap;

    #[test]
    fn annotation_uses_the_text_box_and_keeps_inner_seams_flush() {
        let band = AnnotationBand::new(px(15.), px(24.), px(5.));
        let (whole, caps) = band.geometry(px(10.), px(20.)..px(50.), [true, true]);
        assert_eq!(whole, Bounds::new(point(px(18.), px(12.)), size(px(34.), px(19.))));
        assert_eq!((caps.top_left, caps.bottom_right), (px(5.), px(5.)));
        let (left, a) = band.geometry(px(10.), px(20.)..px(38.), [true, false]);
        let (right, b) = band.geometry(px(10.), px(38.)..px(50.), [false, true]);
        assert_eq!((left.right(), right.left()), (px(38.), px(38.)));
        assert_eq!((a.top_right, b.bottom_left), (px(0.), px(0.)));
        assert_eq!((left.left(), right.right()), (whole.left(), whole.right()));
        // A tight line still has a clear edge above and below the ink.
        let tight = AnnotationBand::new(px(24.), px(26.), px(0.));
        let (mark, corners) = tight.geometry(px(7.), px(2.)..px(3.), [true, true]);
        assert_eq!((mark.top(), mark.bottom(), corners.top_right), (px(8.), px(32.), px(0.)));
    }

    #[test]
    fn logical_line_edge_handles_single_and_multiline_text() {
        let s = "alpha\nbeta gamma\ndelta";
        assert_eq!(logical_line_edge(s, 2, false), 0);
        assert_eq!(logical_line_edge(s, 2, true), 5);
        assert_eq!(logical_line_edge(s, 9, false), 6);
        assert_eq!(logical_line_edge(s, 9, true), 16);
        assert_eq!(logical_line_edge(s, 6, false), 6);
        assert_eq!(logical_line_edge(s, 16, true), 16);
        assert_eq!(logical_line_edge(s, 18, false), 17);
        assert_eq!(logical_line_edge(s, 18, true), s.len());
    }

    #[test]
    fn visual_line_edge_fallback_snaps_out_of_internal_links() {
        let id = "0123456789abcdef0123456789abcdef";
        let raw = format!("see [page](flowie:{id}) here");
        let map = EditMap::new(&raw, false);
        assert_eq!(visual_line_edge(&raw, 10, &map, None, None, false), 0);
        assert_eq!(visual_line_edge(&raw, 10, &map, None, None, true), raw.len());
        assert_eq!(visual_line_edge("", 0, &EditMap::new("", false), None, None, true), 0);
    }
}
