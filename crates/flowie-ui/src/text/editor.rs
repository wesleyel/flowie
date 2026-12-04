//! Pure text layout & selection geometry helpers used by rich node editors and `TextField`.

use gpui::{fill, point, px, Bounds, Hsla, Pixels, Point, TextLayout, Window};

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

/// Line-by-line selection rectangles in window coordinates for `disp_range` inside `layout`.
pub fn selection_bounds_in_layout(layout: &TextLayout, disp_range: std::ops::Range<usize>, bounds: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
    let lh = layout.line_height();
    let Some(a) = layout.position_for_index(disp_range.start) else {
        return Vec::new();
    };
    if disp_range.is_empty() {
        return vec![Bounds::new(a, gpui::size(px(1.), lh))];
    }
    let Some(b) = layout.position_for_index(disp_range.end) else {
        return vec![Bounds::new(a, gpui::size(px(1.), lh))];
    };
    if (a.y - b.y).abs() < px(1.) {
        return vec![Bounds::from_corners(a, point(b.x.max(a.x + px(1.)), a.y + lh))];
    }
    let mut rects = vec![Bounds::from_corners(a, point(bounds.right().max(a.x + px(1.)), a.y + lh))];
    let mut y = a.y + lh;
    while y + lh <= b.y + px(0.5) {
        rects.push(Bounds::from_corners(point(bounds.left(), y), point(bounds.right().max(bounds.left() + px(1.)), y + lh)));
        y += lh;
    }
    rects.push(Bounds::from_corners(point(bounds.left(), b.y), point(b.x.max(bounds.left() + px(1.)), b.y + lh)));
    rects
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
