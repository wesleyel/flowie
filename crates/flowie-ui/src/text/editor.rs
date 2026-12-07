//! Pure text layout & selection geometry helpers used by rich node editors and `TextField`.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    fill, point, px, size, App, Bounds, Corners, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels, Point,
    SharedString, StyledText, TextLayout, TextRun, Window,
};

use crate::text::rich::{EditMap, PillSpan};
use crate::text::segmented::SegmentedLayout;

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
    let pos = layout.position_for_index(disp)?;
    let target_y = pos.y + layout.line_height() * 0.5 + offset_y;
    if target_y < bounds.top() || target_y > bounds.bottom() {
        return None;
    }
    let ix = match layout.index_for_position(point(pos.x, target_y)) {
        Ok(i) | Err(i) => i,
    };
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

/// Paint rounded pill underlays behind inline tags, mentions, dates, code spans,
/// and internal links without changing glyph advances (`±2px` horizontal bleed,
/// font-size-derived height centered within the line box).
pub fn paint_pills(layout: &TextLayout, pills: &[PillSpan], radius: Pixels, window: &mut Window) {
    if pills.is_empty() {
        return;
    }
    let bounds = layout.bounds();
    let lh = layout.line_height();
    let mut logical_start = 0usize;
    let mut y = bounds.origin.y;
    for line in layout.line_layouts() {
        let fs = line.unwrapped_layout.font_size;
        let pill_h = if fs > px(0.) { (fs * 1.34).round().min(lh - px(2.)).max(px(1.)) } else { (lh - px(4.)).max(px(1.)) };
        let pill_y_off = ((lh - pill_h) * 0.5).floor();
        let mut sub_start = 0usize;
        let sub_ends = line.wrap_boundaries().iter().map(|wb| line.runs()[wb.run_ix].glyphs[wb.glyph_ix].index).chain([line.len()]);
        for sub_end in sub_ends {
            let abs_start = logical_start + sub_start;
            let abs_end = logical_start + sub_end;
            let pill_y = y + pill_y_off;
            for pill in pills {
                let s = pill.disp_range.start.max(abs_start);
                let e = pill.disp_range.end.min(abs_end);
                if s < e {
                    let line_x0 = line.unwrapped_layout.x_for_index(sub_start);
                    let x0 = bounds.origin.x + line.unwrapped_layout.x_for_index(s - logical_start) - line_x0;
                    let x1 = bounds.origin.x + line.unwrapped_layout.x_for_index(e - logical_start) - line_x0;
                    if x1 > x0 {
                        let left_cap = s > pill.disp_range.start || pill.cap_left;
                        let right_cap = e < pill.disp_range.end || pill.cap_right;
                        let bleed_l = if left_cap { px(2.) } else { px(0.) };
                        let bleed_r = if right_cap { px(2.) } else { px(0.) };
                        let rl = if left_cap { radius } else { px(0.) };
                        let rr = if right_cap { radius } else { px(0.) };
                        let quad = Bounds::new(point(x0 - bleed_l, pill_y), size(x1 - x0 + bleed_l + bleed_r, pill_h));
                        let corners = Corners { top_left: rl, top_right: rr, bottom_right: rr, bottom_left: rl };
                        window.paint_quad(fill(quad, pill.bg).corner_radii(corners));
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
        paint_pills(self.styled.layout(), &self.pills, self.radius, window);
        self.styled.paint(id, inspector_id, bounds, request_layout, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::rich::EditMap;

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
        let id = flowie_core::NodeId::random();
        let raw = format!("see [page](flowie:{id}) here");
        let map = EditMap::new(&raw, false);
        assert_eq!(visual_line_edge(&raw, 10, &map, None, None, false), 0);
        assert_eq!(visual_line_edge(&raw, 10, &map, None, None, true), raw.len());
        assert_eq!(visual_line_edge("", 0, &EditMap::new("", false), None, None, true), 0);
    }
}
